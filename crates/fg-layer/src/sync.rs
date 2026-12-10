use crate::registry::*;
use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};


/// Serialises every use of the game's queue and swapchain between the game's threads and the
/// presenter thread; only taken while presentation is on.
pub(crate) static QUEUE_LOCK: Mutex<()> = Mutex::new(());

pub(crate) static PRESENT_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) static LAST_PRESENT: AtomicI32 = AtomicI32::new(0);

/// Switches the queue lock on or off. Switching off first runs `flush`, so no queued present is
/// still using the queue without the lock once the game's threads stop taking it.
pub(crate) fn set_present_active(active: bool, flush: impl FnOnce()) {
    set_flag_flushing(&PRESENT_ACTIVE, active, flush);
}

fn set_flag_flushing(flag: &AtomicBool, active: bool, flush: impl FnOnce()) {
    if !active && flag.load(Ordering::Relaxed) {
        flush();
    }
    flag.store(active, Ordering::Relaxed);
}

pub(crate) fn queue_guard() -> Option<MutexGuard<'static, ()>> {
    PRESENT_ACTIVE
        .load(Ordering::Relaxed)
        .then(|| QUEUE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

pub(crate) unsafe extern "system" fn queue_submit(
    queue: vk::Queue,
    count: u32,
    submits: *const vk::SubmitInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let Some(function) = device_fns(queue.as_raw()).queue_submit else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let _guard = queue_guard();
    function(queue, count, submits, fence)
}

pub(crate) unsafe extern "system" fn queue_submit2(
    queue: vk::Queue,
    count: u32,
    submits: *const vk::SubmitInfo2<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let Some(function) = device_fns(queue.as_raw()).queue_submit2 else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let _guard = queue_guard();
    function(queue, count, submits, fence)
}

pub(crate) unsafe extern "system" fn queue_bind_sparse(
    queue: vk::Queue,
    count: u32,
    binds: *const vk::BindSparseInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let Some(function) = device_fns(queue.as_raw()).queue_bind_sparse else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let _guard = queue_guard();
    function(queue, count, binds, fence)
}

pub(crate) unsafe extern "system" fn queue_wait_idle(queue: vk::Queue) -> vk::Result {
    let Some(function) = device_fns(queue.as_raw()).queue_wait_idle else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let _guard = queue_guard();
    function(queue)
}

/// While presentation is on, a blocking acquire must not hold the queue lock, or the presenter
/// thread could never release the image the game is waiting for.
pub(crate) fn poll_acquire(timeout: u64, mut attempt: impl FnMut() -> vk::Result) -> vk::Result {
    let deadline = (timeout != u64::MAX).then(|| Instant::now() + Duration::from_nanos(timeout));
    loop {
        let result = attempt();
        if result != vk::Result::NOT_READY && result != vk::Result::TIMEOUT {
            return result;
        }
        if timeout == 0 {
            return vk::Result::NOT_READY;
        }
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return vk::Result::TIMEOUT;
        }
        std::thread::sleep(Duration::from_micros(300));
    }
}

pub(crate) unsafe extern "system" fn acquire_next_image(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    timeout: u64,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
    index: *mut u32,
) -> vk::Result {
    let Some(function) = device_fns(device.as_raw()).acquire_next_image else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if !PRESENT_ACTIVE.load(Ordering::Relaxed) {
        return function(device, swapchain, timeout, semaphore, fence, index);
    }
    poll_acquire(timeout, || {
        let _guard = queue_guard();
        function(device, swapchain, 0, semaphore, fence, index)
    })
}

pub(crate) unsafe extern "system" fn acquire_next_image2(
    device: vk::Device,
    info: *const vk::AcquireNextImageInfoKHR<'_>,
    index: *mut u32,
) -> vk::Result {
    let Some(function) = device_fns(device.as_raw()).acquire_next_image2 else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if !PRESENT_ACTIVE.load(Ordering::Relaxed) {
        return function(device, info, index);
    }
    let timeout = (*info).timeout;
    let mut polled = *info;
    polled.timeout = 0;
    poll_acquire(timeout, || {
        let _guard = queue_guard();
        function(device, &polled, index)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_present_flushes_before_the_lock_is_dropped() {
        let flag = AtomicBool::new(false);
        set_flag_flushing(&flag, true, || panic!("entering must not flush"));
        let mut observed = None;
        set_flag_flushing(&flag, false, || observed = Some(flag.load(Ordering::Relaxed)));
        assert_eq!(observed, Some(true));
        assert!(!flag.load(Ordering::Relaxed));
        set_flag_flushing(&flag, false, || panic!("already off, nothing to flush"));
    }
}
