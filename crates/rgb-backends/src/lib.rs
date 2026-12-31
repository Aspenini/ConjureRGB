//! Lighting drivers for real hardware.
//!
//! Each driver is in two parts. The protocol ([`logitech`], [`msi`], [`asus_neo`], [`asus_aura`],
//! [`chimera`], [`lamp_array`]) turns colours into bytes and works over a small trait, so it is tested without
//! hardware. The transport (`windows`) finds devices and moves those bytes.
//!
//! Detection reads only what Windows already knows. Nothing is sent to a device until the user
//! has enabled it, apart from the [`questions`] of a hardware report, if the user wants them asked.

pub mod asus_aura;
pub mod asus_neo;
pub mod chimera;
pub mod lamp_array;
pub mod logitech;
pub mod msi;
pub mod questions;
#[cfg(windows)]
mod windows;

use rgb_core::hardware::Hardware;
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

/// What this PC says about its lighting hardware. With `ask`, some devices that have no driver here
/// are asked about their lights.
pub fn survey(ask: bool) -> Hardware {
    #[cfg(windows)]
    return windows::survey(ask);
    #[cfg(not(windows))]
    {
        let _ = ask;
        Hardware::default()
    }
}

/// Input and output reports of one HID collection. Reports start with their id.
pub trait Reports: Send {
    fn write(&mut self, report: &[u8]) -> Result<(), DeviceError>;
    /// The next input report, or `None` if there is none within `timeout`.
    fn read(&mut self, report: &mut [u8], timeout: Duration) -> Result<Option<usize>, DeviceError>;
}
