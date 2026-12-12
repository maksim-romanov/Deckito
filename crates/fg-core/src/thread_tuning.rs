//! Per-thread scheduler tuning for the threads that sleep towards a deadline.

/// Lowers the kernel's timer slack for the calling thread from the default 50 us, so sleeps
/// before a present end closer to their deadline.
#[cfg(target_os = "linux")]
pub fn reduce_timer_slack() {
    const PR_SET_TIMERSLACK: i32 = 29;
    extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }
    // SAFETY: PR_SET_TIMERSLACK takes four unsigned long arguments, all passed as u64; it only changes the calling thread's own slack and touches no memory.
    unsafe {
        prctl(PR_SET_TIMERSLACK, 1u64, 0u64, 0u64, 0u64);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn reduce_timer_slack() {}
