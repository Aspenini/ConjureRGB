//! Types shared by every part of the application: devices, drivers, configuration and the local
//! IPC messages. Nothing here touches hardware or an operating-system API.

#![forbid(unsafe_code)]

pub mod config;
mod device;
pub mod hardware;
pub mod ipc;
mod live;
mod log;
mod paths;

pub use device::*;
pub use live::{Analyzer, Listen, Live, Sense, Sensor, SoundApp};
pub use log::{LogLevel, Logger};
pub use paths::{HOME_VARIABLE, PORTABLE_MARK, Paths, stable_hash};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// An 8-bit sRGB colour, written `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }
}

impl From<[u8; 3]> for Rgb {
    fn from([r, g, b]: [u8; 3]) -> Self {
        Rgb { r, g, b }
    }
}

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

impl std::str::FromStr for Rgb {
    type Err = rexf::ParseColorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse::<rexf::Color>().map(|c| c.to_rgb8().into())
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}
