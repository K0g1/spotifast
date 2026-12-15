//! A lower frame limit is a *one-shot* wait. A coalesced thread sleep can
//! miss several beats on macOS. Ask for minimum leeway on this timer only,
//! without elevating the app's priority, running a timer thread or spinning.
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Clock(Option<OwnedFd>);

impl Clock {
    pub(super) fn sleep_until(&mut self, deadline: Instant) {
        if self.0.is_none() {
            self.0 = make_queue();
        }
        if let Some(queue) = self.0.as_ref() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return;
            }
            if wait_once(queue, remaining) {
                return;
            }
            // Interrupted, unavailable or unexpected timer. Closing the
            // descriptor also removes any event still waiting on its queue.
            self.0 = None;
        }
        let rest = deadline.saturating_duration_since(Instant::now());
        if !rest.is_zero() {
            std::thread::sleep(rest);
        }
    }
}

fn make_queue() -> Option<OwnedFd> {
    // SAFETY: kqueue has no arguments. A successful call returns a new
    // descriptor owned exclusively by this window's pacer.
    let raw = unsafe { libc::kqueue() };
    if raw < 0 {
        return None;
    }
    // SAFETY: the fresh descriptor is valid, has no other owner and is
    // closed by OwnedFd, including when marking it close-on-exec fails.
    let queue = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: F_SETFD accepts FD_CLOEXEC as its integer argument.
    (unsafe { libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) } == 0).then_some(queue)
}

fn wait_once(queue: &OwnedFd, remaining: Duration) -> bool {
    // The pacer requests no more than one frame at 30 Hz. Keep even a
    // malformed request bounded, and provide a separate syscall timeout.
    let nanos = remaining.as_nanos().min(34_000_000) as i64;
    let request = libc::kevent64_s {
        ident: 1,
        filter: libc::EVFILT_TIMER,
        flags: libc::EV_ADD | libc::EV_ONESHOT,
        fflags: libc::NOTE_NSECONDS | libc::NOTE_CRITICAL,
        data: nanos,
        udata: 0,
        ext: [0; 2],
    };
    let timeout = libc::timespec {
        tv_sec: 0,
        tv_nsec: nanos + 20_000_000,
    };
    let mut result = request;
    // SAFETY: one initialized change, space for one response, and a valid
    // relative timeout. The kernel retains no pointers to these values.
    let count =
        unsafe { libc::kevent64(queue.as_raw_fd(), &request, 1, &mut result, 1, 0, &timeout) };
    count == 1
        && result.ident == request.ident
        && result.filter == libc::EVFILT_TIMER
        && result.flags & libc::EV_ERROR == 0
        && result.data > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_fires_once_and_the_queue_can_be_reused() {
        let queue = make_queue().expect("an event queue");
        for _ in 0..2 {
            assert!(wait_once(&queue, Duration::from_millis(2)));
        }
        // SAFETY: an empty change list, a single output slot and a zero
        // timeout poll the same private queue without blocking.
        let mut event = std::mem::MaybeUninit::<libc::kevent64_s>::uninit();
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let pending = unsafe {
            libc::kevent64(
                queue.as_raw_fd(),
                std::ptr::null(),
                0,
                event.as_mut_ptr(),
                1,
                0,
                &timeout,
            )
        };
        assert_eq!(pending, 0);
        // SAFETY: F_GETFD has no third argument; this descriptor is live.
        let flags = unsafe { libc::fcntl(queue.as_raw_fd(), libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
    }
}
