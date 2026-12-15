//! Opt-in read-only Metal instrumentation for a disposable benchmark build.

mod recorder;

use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use block2::RcBlock;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::sel;
use objc2_metal::MTLDrawable;
use objc2_quartz_core::CACurrentMediaTime;

const CAPACITY: usize = 16_384;
static NEXT_SURFACE: AtomicU64 = AtomicU64::new(1);
static TRACE: OnceLock<Option<Trace>> = OnceLock::new();
static HANDLER_SUPPORTED: OnceLock<bool> = OnceLock::new();

struct Trace {
    path: PathBuf,
    frames: recorder::Recorder,
}

unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
}

pub(super) fn next_surface_id() -> u64 {
    NEXT_SURFACE.fetch_add(1, Ordering::Relaxed)
}

fn start() -> Option<Trace> {
    let path = PathBuf::from(std::env::var_os("MOTION_METAL_TRACE")?);
    if !path.is_absolute() {
        let _ = writeln!(
            std::io::stderr(),
            "MOTION_METAL_TRACE must use an absolute path"
        );
        return None;
    }
    // SAFETY: finish takes no context and only reads process-lifetime state.
    // libc calls it during orderly exit. Abort/kill can leave no trace.
    if unsafe { atexit(finish) } != 0 {
        let _ = writeln!(
            std::io::stderr(),
            "Motion Metal trace could not register exit"
        );
        return None;
    }
    Some(Trace {
        path,
        frames: recorder::Recorder::new(CAPACITY),
    })
}

extern "C" fn finish() {
    let Some(Some(trace)) = TRACE.get() else {
        return;
    };
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&trace.path)
        .and_then(|file| {
            trace.frames.write_tsv(BufWriter::new(&file))?;
            file.sync_all()
        });
    if let Err(error) = result {
        let _ = writeln!(
            std::io::stderr(),
            "Motion Metal trace export failed: {error}"
        );
    }
}

pub(super) fn before_present(
    surface: u64,
    drawable: &ProtocolObject<dyn MTLDrawable>,
    transaction: bool,
) {
    let Some(trace) = TRACE.get_or_init(start).as_ref() else {
        return;
    };
    // Apple documents these three selectors beginning with macOS 10.15.4.
    // The app runs on 11+, but verify the actual drawable's APIs as well.
    let supported = *HANDLER_SUPPORTED.get_or_init(|| {
        objc2::available!(macos = 11.0)
            && drawable.respondsToSelector(sel!(addPresentedHandler:))
            && drawable.respondsToSelector(sel!(presentedTime))
            && drawable.respondsToSelector(sel!(drawableID))
    });
    let id = supported.then(|| drawable.drawableID() as u64);
    let Some(slot) = trace
        .frames
        .begin(surface, id, CACurrentMediaTime(), transaction)
    else {
        return;
    };
    if !supported {
        return;
    }
    let handler = RcBlock::new(move |draw: NonNull<ProtocolObject<dyn MTLDrawable>>| {
        let callback_s = CACurrentMediaTime();
        // SAFETY: the callback's drawable is alive for this invocation.
        // No drawable pointers are retained or sent to another thread.
        let presented_s = unsafe { draw.as_ref() }.presentedTime();
        slot.complete(presented_s, callback_s);
    });
    // SAFETY: RcBlock supplies the block signature Metal requires, and
    // Metal copies its callback. It captures only a shared static Slot.
    unsafe { drawable.addPresentedHandler(RcBlock::as_ptr(&handler)) };
}
