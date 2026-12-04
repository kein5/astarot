//! For the stand-in workers their owner ends with SIGTERM: once one has begun to exit, SIGTERM
//! no longer cuts its exit short.
//!
//! Under coverage (`cargo llvm-cov`), a program writes its profile in an `atexit` handler that the
//! profiler registers before `main`. The owners end a worker with SIGTERM right after its last
//! answer or right after asking it to quit (`OwnedChild::end`), often while it is writing that
//! profile, and the profile is left empty or cut short. llvm-profdata cannot read it, and one such
//! profile stopped the merge of the core's whole coverage. `atexit` handlers run in the reverse
//! order of their registration, so the one registered here runs before the profiler's and ignores
//! SIGTERM from then on; the owner's grace period before SIGKILL covers the write. A worker that
//! has not begun to exit still ends on SIGTERM.

/// Call it first in `main`.
pub fn ignore_sigterm_while_exiting() {
    #[cfg(unix)]
    {
        extern "C" fn ignore_sigterm() {
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
            }
        }
        unsafe {
            libc::atexit(ignore_sigterm);
        }
    }
}
