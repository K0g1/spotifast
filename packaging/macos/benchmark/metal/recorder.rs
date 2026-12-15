//! Benchmark-only, bounded presentation samples. No locks, allocation or
//! I/O from the Metal callback. The buffer lives until normal process exit.

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::{boxed::Box, vec::Vec};

const COMMITTED: u8 = 1;
const TRANSACTION: u8 = 2;
const SUPPORTED: u8 = 4;

pub(super) struct Recorder {
    issued: AtomicU64,
    slots: Box<[Slot]>,
}

#[derive(Default)]
pub(super) struct Slot {
    // Write metadata first, then publish it with flags.
    flags: AtomicU8,
    surface: AtomicU64,
    drawable: AtomicU64,
    submitted: AtomicU64,
    // Publish the two returned times together with outcome=2. Outcome=1
    // reserves the write so even a duplicate callback cannot mix two pairs.
    outcome: AtomicU8,
    presented: AtomicU64,
    callback: AtomicU64,
}

impl Recorder {
    pub(super) fn new(capacity: usize) -> Self {
        let mut slots = Vec::with_capacity(capacity);
        slots.resize_with(capacity, Slot::default);
        Self {
            issued: AtomicU64::new(0),
            slots: slots.into_boxed_slice(),
        }
    }

    pub(super) fn begin(
        &self,
        surface: u64,
        drawable: Option<u64>,
        submitted: f64,
        transaction: bool,
    ) -> Option<&Slot> {
        let index = self.issued.fetch_add(1, Ordering::Relaxed);
        let slot = self.slots.get(usize::try_from(index).ok()?)?;
        slot.surface.store(surface, Ordering::Relaxed);
        slot.submitted.store(submitted.to_bits(), Ordering::Relaxed);
        let mut flags = COMMITTED;
        if transaction {
            flags |= TRANSACTION;
        }
        if let Some(drawable) = drawable {
            slot.drawable.store(drawable, Ordering::Relaxed);
            flags |= SUPPORTED;
        }
        slot.flags.store(flags, Ordering::Release);
        Some(slot)
    }

    pub(super) fn write_tsv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(
            out,
            "index\tsurface\tdrawable_id\tsubmitted_s\tpresented_s\tcallback_s\tmode\tstatus"
        )?;
        let submissions = self.issued.load(Ordering::Acquire);
        let written = submissions.min(self.slots.len() as u64);
        for (index, slot) in self.slots.iter().take(written as usize).enumerate() {
            write!(out, "{}\t", index + 1)?;
            let flags = slot.flags.load(Ordering::Acquire);
            if flags & COMMITTED == 0 {
                // Exit raced a submission: log it as unknown, never zero.
                writeln!(out, "\t\t\t\t\t\tmissing")?;
                continue;
            }
            let surface = slot.surface.load(Ordering::Relaxed);
            let submitted = f64::from_bits(slot.submitted.load(Ordering::Relaxed));
            write!(out, "{surface}\t")?;
            let supported = flags & SUPPORTED != 0;
            if supported {
                write!(out, "{}", slot.drawable.load(Ordering::Relaxed))?;
            }
            write!(out, "\t{submitted:.9}\t")?;
            let mode = if flags & TRANSACTION != 0 {
                "transaction"
            } else {
                "queue"
            };
            let status = if !supported {
                write!(out, "\t\t")?;
                "unsupported"
            } else if slot.outcome.load(Ordering::Acquire) != 2 {
                write!(out, "\t\t")?;
                "missing"
            } else {
                let presented = f64::from_bits(slot.presented.load(Ordering::Relaxed));
                let callback = f64::from_bits(slot.callback.load(Ordering::Relaxed));
                if !presented.is_finite() || presented < 0.0 || !callback.is_finite() {
                    if callback.is_finite() {
                        write!(out, "\t{callback:.9}\t")?;
                    } else {
                        write!(out, "\t\t")?;
                    }
                    "invalid"
                } else if presented == 0.0 {
                    write!(out, "0\t{callback:.9}\t")?;
                    "zero"
                } else {
                    write!(out, "{presented:.9}\t{callback:.9}\t")?;
                    "presented"
                }
            };
            writeln!(out, "{mode}\t{status}")?;
        }
        writeln!(
            out,
            "# end\tsubmissions={submissions}\twritten={written}\toverflow={}",
            submissions - written
        )?;
        out.flush()
    }
}

impl Slot {
    pub(super) fn complete(&self, presented: f64, callback: f64) {
        if self
            .outcome
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            self.presented.store(presented.to_bits(), Ordering::Relaxed);
            self.callback.store(callback.to_bits(), Ordering::Relaxed);
            self.outcome.store(2, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    #[test]
    fn callback_order_does_not_erase_submissions_or_invent_drops() {
        let r = Recorder::new(5);
        let first = r.begin(1, Some(0), 1.000, false).unwrap();
        let second = r.begin(1, Some(1), 1.008, true).unwrap();
        r.begin(2, Some(0), 1.016, false).unwrap();
        r.begin(2, None, 1.024, true).unwrap();
        let invalid = r.begin(2, Some(1), 1.032, false).unwrap();
        assert!(r.begin(2, Some(2), 1.040, false).is_none());
        second.complete(0.0, 1.073);
        first.complete(1.020, 1.076);
        first.complete(1.080, 1.082); // first callback wins
        invalid.complete(f64::NAN, 1.100);

        let mut out = Vec::new();
        r.write_tsv(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 7);
        assert!(text.contains("1\t1\t0\t1.000000000\t1.020000000\t1.076000000\tqueue\tpresented\n"));
        assert!(text.contains("2\t1\t1\t1.008000000\t0\t1.073000000\ttransaction\tzero\n"));
        assert!(text.contains("3\t2\t0\t1.016000000\t\t\tqueue\tmissing\n"));
        assert!(text.contains("4\t2\t\t1.024000000\t\t\ttransaction\tunsupported\n"));
        assert!(text.contains("5\t2\t1\t1.032000000\t\t1.100000000\tqueue\tinvalid\n"));
        assert!(text.ends_with("# end\tsubmissions=6\twritten=5\toverflow=1\n"));
    }

    #[test]
    fn concurrent_callbacks_never_see_a_reused_slot() {
        let r = Recorder::new(3072);
        std::thread::scope(|scope| {
            for thread in 0..3 {
                let r = &r;
                scope.spawn(move || {
                    for n in 0..1024 {
                        let t = 3.0 + f64::from(thread) + f64::from(n) / 10000.0;
                        r.begin(thread as u64 + 1, Some(n as u64), t, false)
                            .unwrap()
                            .complete(t + 0.008, t + 0.010);
                    }
                });
            }
        });
        let mut out = Vec::new();
        r.write_tsv(&mut out).unwrap();
        let trace = String::from_utf8(out).unwrap();
        assert_eq!(
            trace
                .lines()
                .filter(|line| line.ends_with("\tpresented"))
                .count(),
            3072
        );
        assert!(trace.ends_with("# end\tsubmissions=3072\twritten=3072\toverflow=0\n"));
        for (index, row) in trace.lines().skip(1).take(3072).enumerate() {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(fields.len(), 8);
            assert_eq!(fields[0].parse::<usize>().unwrap(), index + 1);
            let submit = fields[3].parse::<f64>().unwrap();
            let shown = fields[4].parse::<f64>().unwrap();
            let callback = fields[5].parse::<f64>().unwrap();
            assert!(((shown - submit) - 0.008).abs() < 1e-9);
            assert!(((callback - submit) - 0.010).abs() < 1e-9);
        }
    }
}
