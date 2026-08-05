//! The single HID output seam.
//!
//! Input sources (the IMU in block C, breath in block E, a button meanwhile)
//! push updates in here. Whichever transport is active drains them and turns
//! them into reports. Adding BLE in block F means adding a consumer, not
//! touching any producer.

use defmt::Format;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;

/// One pointer update, already in HID mouse units.
#[derive(Clone, Copy, Default, Format)]
pub struct MouseUpdate {
    /// Rightwards is positive.
    pub dx: i8,
    /// Downwards is positive, matching the HID convention rather than maths.
    pub dy: i8,
    /// Up is positive.
    pub wheel: i8,
    /// Bit 0 left, bit 1 right, bit 2 middle.
    pub buttons: u8,
}

/// A queue rather than a latest-value signal, because movement is a stream of
/// deltas and a dropped delta is lost distance. Deliberately short: if a
/// transport stalls, stale motion is worse than none, so producers block instead
/// of building a backlog.
static OUTPUT: Channel<CriticalSectionRawMutex, MouseUpdate, 8> = Channel::new();

/// Queues an update for the active transport. Waits if the queue is full.
pub async fn send(update: MouseUpdate) {
    OUTPUT.send(update).await;
}

/// Takes the next update. Exactly one transport should be draining at a time,
/// which is what block F's USB-or-BLE switch will guarantee.
pub async fn receive() -> MouseUpdate {
    OUTPUT.receive().await
}
