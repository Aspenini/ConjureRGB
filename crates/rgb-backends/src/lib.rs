//! Lighting drivers for real hardware.
//!
//! Each driver is in two parts. The protocol ([`logitech`], [`msi`], [`asus_neo`],
//! [`lamp_array`]) turns colours into bytes and works over a small trait, so it is tested without
//! hardware. The transport (`windows`) finds devices and moves those bytes.
//!
//! Detection reads only what Windows already knows. Nothing is sent to a device until the user
//! has enabled it.

pub mod asus_neo;
pub mod lamp_array;
pub mod logitech;
pub mod msi;
#[cfg(windows)]
mod windows;

use rgb_core::{Backend, DeviceError};
use std::time::Duration;

/// Every backend for this platform.
pub fn all() -> Vec<Box<dyn Backend>> {
    #[cfg(windows)]
    return vec![
        Box::new(windows::HidBackend),
        Box::new(windows::NvidiaBackend),
        Box::new(windows::LampArrayBackend),
    ];
    #[cfg(not(windows))]
    Vec::new()
}

/// Input and output reports of one HID collection. Reports start with their id.
pub trait Reports: Send {
    fn write(&mut self, report: &[u8]) -> Result<(), DeviceError>;
    /// The next input report, or `None` if there is none within `timeout`.
    fn read(&mut self, report: &mut [u8], timeout: Duration) -> Result<Option<usize>, DeviceError>;
}
