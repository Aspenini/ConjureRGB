//! Messages between the engine and its clients: the window and the command line.
//!
//! Each message is one line of JSON. A client sends a [`Request`] and reads one [`Response`].

use crate::config::{DevicePrefs, Settings};
use crate::hardware::Hardware;
use crate::{DeviceInfo, Listen, Live, Rgb, SoundApp, config::Lighting};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Read, Write};

/// Bumped when a message changes shape, so mismatched programs say so.
pub const PROTOCOL: u32 = 9;
/// Longest accepted line. An imported effect is at most 1 MiB, more once escaped.
pub const MAX_LINE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum Request {
    Status,
    Effects,
    SetLighting {
        #[serde(flatten)]
        change: LightingChange,
    },
    /// Sets one parameter of an effect; `null` returns it to its default.
    SetParameter {
        effect: String,
        parameter: String,
        value: Option<rexf::Value>,
    },
    SetDeviceEnabled {
        device: String,
        enabled: bool,
        /// Must be true to enable a device whose driver is experimental for the first time.
        #[serde(default)]
        accept_experimental: bool,
    },
    /// Replaces a device's preferences. `enabled` and the acceptance flag are not changed.
    SetDevicePrefs {
        device: String,
        prefs: Box<DevicePrefs>,
    },
    ForgetDevice {
        device: String,
    },
    /// Flashes an enabled device.
    Identify {
        device: String,
    },
    /// Lights one LED of a resizable zone and nothing else on the device, to find out how many are
    /// attached. `null` ends it. It also ends when the device's preferences change, and by
    /// itself after a while.
    ShowLed {
        device: String,
        led: Option<OneLed>,
    },
    /// Shows a plain color on an enabled device, going through all of them and then ending, or
    /// staying on one. `null` ends it. The device's own settings apply, so that they can be tuned
    /// to it. Staying ends by itself after a while.
    TestColors {
        device: String,
        test: Option<ColorTest>,
    },
    Rescan,
    /// Asks which apps have sound that could be followed.
    SoundApps,
    SetSettings {
        settings: Settings,
    },
    /// Adds an effect from REXF text and returns its id.
    ImportEffect {
        source: String,
        #[serde(default)]
        select: bool,
    },
    /// Replaces an effect that is not built in, as while it is being edited. What was chosen for
    /// its parameters is forgotten, as the new text can have it as defaults.
    EditEffect {
        effect: String,
        source: String,
    },
    DeleteEffect {
        effect: String,
    },
    /// Uses another profile.
    UseProfile {
        name: String,
    },
    /// Starts a profile that is the same as the one in use, and uses it.
    AddProfile {
        name: String,
    },
    /// Gives the profile in use another name.
    RenameProfile {
        name: String,
    },
    DeleteProfile {
        name: String,
    },
    Diagnostics,
    /// A report on the hardware, to have more of it supported. Takes a few seconds with `ask`, which
    /// lets the engine send questions to devices without a driver.
    Hardware {
        #[serde(default)]
        ask: bool,
    },
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorTest {
    All,
    Only(TestColor),
}

/// The first three use one channel each, so nothing else can show unless something is wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TestColor {
    Red,
    Green,
    Blue,
    /// Turns pale on LEDs that need their gamma corrected.
    Amber,
}

impl TestColor {
    pub const ALL: [TestColor; 4] =
        [TestColor::Red, TestColor::Green, TestColor::Blue, TestColor::Amber];

    pub fn label(self) -> &'static str {
        match self {
            TestColor::Red => "Red",
            TestColor::Green => "Green",
            TestColor::Blue => "Blue",
            TestColor::Amber => "Amber",
        }
    }

    pub fn color(self) -> Rgb {
        match self {
            TestColor::Red => Rgb::new(255, 0, 0),
            TestColor::Green => Rgb::new(0, 255, 0),
            TestColor::Blue => Rgb::new(0, 0, 255),
            TestColor::Amber => Rgb::new(255, 154, 46),
        }
    }
}

/// One LED of a zone, counted from 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneLed {
    pub zone: String,
    pub index: usize,
}

/// Fields left out stay as they are. Speed, brightness and direction are those of the selected
/// effect, which is the new one if the change also selects one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listen: Option<Listen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum Response {
    Ok,
    Status(Box<Status>),
    Effects { effects: Vec<EffectEntry> },
    Imported { effect: String, warnings: Vec<String> },
    Diagnostics { report: String },
    SoundApps { apps: Vec<SoundApp> },
    Hardware { report: Box<Hardware> },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub protocol: u32,
    pub version: String,
    /// Changes whenever anything but `time` does.
    pub revision: u64,
    /// Changes whenever the list of effects does.
    pub effects_revision: u64,
    pub lighting: Lighting,
    /// The effect's own clock in seconds, already scaled by speed.
    pub time: f64,
    pub settings: Settings,
    /// The profile in use, and the names of all.
    pub profile: String,
    pub profiles: Vec<String>,
    pub devices: Vec<DeviceStatus>,
    /// Other lighting software that may fight over the same devices.
    pub conflicts: Vec<String>,
    /// ASUS's lighting service is on this PC, so [`Settings::close_aura`] means something.
    pub aura: bool,
    pub scanning: bool,
    /// What the effect follows, while it follows anything besides time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Live>,
    /// Something the user should know, such as a repaired settings file.
    pub notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceStatus {
    pub info: DeviceInfo,
    pub prefs: DevicePrefs,
    pub state: DeviceState,
    pub writes: u64,
    /// The only LED that is lit, while [`Request::ShowLed`] is in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<OneLed>,
    /// The plain color it shows, while [`Request::TestColors`] is in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub testing: Option<TestColor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum DeviceState {
    /// Present and untouched.
    Off,
    Starting,
    Active,
    /// Paused for system sleep.
    Asleep,
    Disconnected,
    Unsupported,
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectEntry {
    pub id: String,
    pub built_in: bool,
    pub document: rexf::Document,
}

impl LightingChange {
    /// Makes the change, apart from checking that the effect exists.
    pub fn apply(&self, lighting: &mut Lighting) {
        if let Some(effect) = &self.effect {
            lighting.effect.clone_from(effect);
        }
        let mut playback = lighting.now();
        playback.speed = self.speed.unwrap_or(playback.speed);
        playback.brightness = self.brightness.unwrap_or(playback.brightness);
        playback.reverse = self.reverse.unwrap_or(playback.reverse);
        lighting.play(playback);
        lighting.paused = self.paused.unwrap_or(lighting.paused);
        if let Some(listen) = &self.listen {
            lighting.listen.clone_from(listen);
        }
    }
}

/// Writes one message as a line.
pub fn send<T: Serialize>(to: &mut impl Write, message: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// Reads one line and parses it. `None` means the other side closed the connection.
pub fn receive<T: for<'de> Deserialize<'de>>(
    from: &mut impl BufRead,
) -> std::io::Result<Option<T>> {
    let mut line = Vec::new();
    from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)?;
    match line.last() {
        None => Ok(None),
        Some(b'\n') => Ok(Some(serde_json::from_slice(&line)?)),
        Some(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "a message was cut short or is too long",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let requests = [
            Request::Status,
            Request::SetLighting {
                change: LightingChange { speed: Some(2.0), ..Default::default() },
            },
            Request::SetParameter {
                effect: "e".into(),
                parameter: "p".into(),
                value: Some(rexf::Value::Text("#ffffff".into())),
            },
            Request::SetDeviceEnabled {
                device: "d".into(),
                enabled: true,
                accept_experimental: false,
            },
        ];
        let mut wire = Vec::new();
        for r in &requests {
            send(&mut wire, r).unwrap();
        }
        let mut from = wire.as_slice();
        for r in &requests {
            assert_eq!(receive::<Request>(&mut from).unwrap().as_ref(), Some(r));
        }
        assert_eq!(receive::<Request>(&mut from).unwrap(), None);
    }

    #[test]
    fn cut_and_foreign_lines_are_errors() {
        assert!(receive::<Request>(&mut &b"{\"command\":\"status\"}"[..]).is_err());
        assert!(receive::<Request>(&mut &b"GET / HTTP/1.1\r\n"[..]).is_err());
        assert!(receive::<Request>(&mut &b"{\"command\":\"format-disk\"}\n"[..]).is_err());
    }
}
