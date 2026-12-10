//! Per-device function tables and the capture flag, readable without taking the global state lock.

use std::sync::atomic::AtomicBool;
use std::sync::RwLock;

use crate::state::{dispatch_key, DeviceFns};

static DEVICES: RwLock<Vec<(usize, DeviceFns)>> = RwLock::new(Vec::new());

/// Mirrors `State::capture` so draw and dispatch hooks can skip the state lock outside capture frames.
pub(crate) static CAPTURING: AtomicBool = AtomicBool::new(false);

pub(crate) fn register_device(key: usize, fns: DeviceFns) {
    let mut devices = DEVICES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    devices.retain(|(existing, _)| *existing != key);
    devices.push((key, fns));
}

pub(crate) fn unregister_device(key: usize) {
    let mut devices = DEVICES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    devices.retain(|(existing, _)| *existing != key);
}

pub(crate) fn device_fns_by_key(key: usize) -> Option<DeviceFns> {
    let devices = DEVICES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    devices
        .iter()
        .find(|(existing, _)| *existing == key)
        .map(|(_, fns)| *fns)
}

pub(crate) fn device_fns(handle: u64) -> DeviceFns {
    device_fns_by_key(dispatch_key(handle)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registering_a_key_again_replaces_it() {
        let key = 0xfeed_0001;
        register_device(key, DeviceFns::default());
        let fns = DeviceFns {
            queue_present: Some(unsafe { std::mem::transmute::<usize, ash::vk::PFN_vkQueuePresentKHR>(8) }),
            ..DeviceFns::default()
        };
        register_device(key, fns);
        assert!(device_fns_by_key(key).unwrap().queue_present.is_some());
        assert!(device_fns_by_key(0xfeed_0002).is_none());
    }
}
