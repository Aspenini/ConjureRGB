//! What a device is and what a driver does.
//!
//! The four stages of a device's life are separate on purpose. [`Backend::detect`] only looks.
//! [`Open::open`] takes control and is called once the user has enabled the device.
//! [`Control::apply`] writes colours. [`Control::finish`] gives the device up.

use crate::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    GraphicsCard,
    Motherboard,
    Memory,
    Keyboard,
    Mouse,
    Headset,
    Fan,
    LedStrip,
    Controller,
    Case,
    CpuCooler,
    #[serde(other)]
    Unknown,
}

impl Category {
    pub const ALL: [Category; 12] = [
        Category::GraphicsCard,
        Category::Motherboard,
        Category::Memory,
        Category::Keyboard,
        Category::Mouse,
        Category::Headset,
        Category::Fan,
        Category::LedStrip,
        Category::Controller,
        Category::Case,
        Category::CpuCooler,
        Category::Unknown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::GraphicsCard => "Graphics card",
            Category::Motherboard => "Motherboard",
            Category::Memory => "Memory",
            Category::Keyboard => "Keyboard",
            Category::Mouse => "Mouse",
            Category::Headset => "Headset",
            Category::Fan => "Fan",
            Category::LedStrip => "LED strip",
            Category::Controller => "RGB controller",
            Category::Case => "Case",
            Category::CpuCooler => "CPU cooler",
            Category::Unknown => "Unknown device",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Connection {
    UsbHid,
    LampArray,
    NvidiaI2c,
    Virtual,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Connection::UsbHid => "USB HID",
            Connection::LampArray => "HID LampArray (Dynamic Lighting)",
            Connection::NvidiaI2c => "NVIDIA GPU I\u{b2}C",
            Connection::Virtual => "Simulated",
        }
    }
}

/// How far a device's support can be trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "level", rename_all = "kebab-case")]
pub enum Support {
    /// This driver has been seen working on this exact hardware.
    Verified,
    /// The protocol is known, but this driver has not been confirmed on this hardware. The user
    /// has to confirm before it is enabled.
    Experimental { note: String },
    /// Recognised, and deliberately left alone.
    Unsupported { reason: String },
}

impl Support {
    pub fn label(&self) -> &'static str {
        match self {
            Support::Verified => "verified",
            Support::Experimental { .. } => "experimental",
            Support::Unsupported { .. } => "not supported",
        }
    }
}

/// What to do with a device's LEDs when the application stops driving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum ExitAction {
    TurnOff,
    /// Hand lighting back to the device's own firmware.
    Release,
    KeepLast,
    /// A rainbow along the LEDs that does not move, for devices whose maker's software shows one
    /// by default and that have no lighting of their own to return to.
    Rainbow,
    RestorePrevious,
    StaticColor {
        color: Rgb,
    },
}

/// [`ExitAction`] without its data, for drivers to state what they can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExitKind {
    TurnOff,
    Release,
    KeepLast,
    Rainbow,
    RestorePrevious,
    StaticColor,
}

impl ExitKind {
    pub fn label(self) -> &'static str {
        match self {
            ExitKind::TurnOff => "Turn off",
            ExitKind::Release => "Release control",
            ExitKind::KeepLast => "Keep last color",
            ExitKind::Rainbow => "Still rainbow",
            ExitKind::RestorePrevious => "Restore previous lighting",
            ExitKind::StaticColor => "Set a color",
        }
    }
}

impl ExitAction {
    pub fn kind(self) -> ExitKind {
        match self {
            ExitAction::TurnOff => ExitKind::TurnOff,
            ExitAction::Release => ExitKind::Release,
            ExitAction::KeepLast => ExitKind::KeepLast,
            ExitAction::Rainbow => ExitKind::Rainbow,
            ExitAction::RestorePrevious => ExitKind::RestorePrevious,
            ExitAction::StaticColor { .. } => ExitKind::StaticColor,
        }
    }

    /// This action if the driver supports it, otherwise the closest thing it can do.
    pub fn supported_by(self, kinds: &[ExitKind]) -> ExitAction {
        if kinds.contains(&self.kind()) {
            self
        } else if self == ExitAction::Release && kinds.contains(&ExitKind::Rainbow) {
            ExitAction::Rainbow
        } else {
            ExitAction::KeepLast
        }
    }
}

/// A group of LEDs that belong together, such as a logo or a header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    /// Stable within the device; preferences are stored under it.
    pub id: String,
    pub name: String,
    /// LED positions within the device, each axis `0..=1`, x right and y down.
    pub leds: Vec<[f32; 2]>,
    /// The most LEDs that can be attached, for headers whose strip length the hardware cannot
    /// report. The user sets the real count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resizable_to: Option<usize>,
}

impl Zone {
    pub fn new(id: &str, name: &str, leds: Vec<[f32; 2]>) -> Self {
        Zone { id: id.into(), name: name.into(), leds, resizable_to: None }
    }

    /// `count` LEDs spread evenly from left to right at height `y`.
    pub fn strip(id: &str, name: &str, count: usize, y: f32) -> Self {
        Zone::new(id, name, spread(count, y))
    }
}

/// `count` positions evenly spaced from left to right; one alone sits in the middle.
pub fn spread(count: usize, y: f32) -> Vec<[f32; 2]> {
    let last = count.saturating_sub(1).max(1) as f32;
    (0..count).map(|i| [if count == 1 { 0.5 } else { i as f32 / last }, y]).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Survives restarts and reconnection to the same port.
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub category: Category,
    pub connection: Connection,
    pub support: Support,
    /// Bus identifiers, for people: `USB 046D:C08B`.
    pub hardware_id: String,
    /// The driver that would handle the device; empty when unsupported.
    pub driver: String,
    pub zones: Vec<Zone>,
    pub exit_actions: Vec<ExitKind>,
    /// Never written faster than this, whatever the configured rate.
    pub max_fps: f32,
    /// The gamma to start with: above 1 for LEDs that show dim channels too brightly.
    #[serde(default = "plain_gamma")]
    pub gamma: f64,
    /// Names a model-specific image. Always absent today; interfaces then draw the category icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

fn plain_gamma() -> f64 {
    1.0
}

impl DeviceInfo {
    pub fn is_supported(&self) -> bool {
        !matches!(self.support, Support::Unsupported { .. })
    }
}

/// Why a device operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceError {
    /// Unplugged, or its driver went away.
    Gone,
    /// It did not answer the way the verified protocol says it does. Nothing more is sent.
    Unexpected(String),
    Io(String),
}

impl std::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeviceError::Gone => f.write_str("the device is no longer connected"),
            DeviceError::Unexpected(m) => write!(f, "the device answered unexpectedly: {m}"),
            DeviceError::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for DeviceError {}

/// Finds devices of one kind. Detection never writes to a device or takes control of it.
pub trait Backend: Send + Sync {
    fn name(&self) -> &'static str;
    fn detect(&self) -> Result<Vec<Detected>, String>;

    /// Facts for a problem report, such as interfaces that were seen but not recognised. Read
    /// only, and free of serial numbers.
    fn diagnostics(&self) -> String {
        String::new()
    }
}

/// A device that is present. `open` is absent when it is unsupported.
pub struct Detected {
    pub info: DeviceInfo,
    pub open: Option<Box<dyn Open>>,
}

/// Takes control of a detected device.
pub trait Open: Send + Sync {
    fn open(&self) -> Result<Opened, DeviceError>;
}

pub struct Opened {
    pub control: Box<dyn Control>,
    /// The real zones, when only the opened device can report them.
    pub zones: Option<Vec<Zone>>,
}

/// An opened device. Used from one thread at a time.
pub trait Control: Send {
    /// Shows one colour per LED, zone after zone in the order of [`DeviceInfo::zones`]. `zones`
    /// gives the number of LEDs in each, which for resizable zones is up to the user.
    fn apply(&mut self, colors: &[Rgb], zones: &[usize]) -> Result<(), DeviceError>;

    /// Ends control. `action` is always one the device's `exit_actions` lists, or `KeepLast`.
    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError>;
}
