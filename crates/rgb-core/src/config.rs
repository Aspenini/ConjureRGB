//! The application's own settings. Portable effects are REXF files and are never stored here;
//! only which one is selected and the values picked for its parameters.

use crate::{ExitAction, LogLevel};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

/// Format of the file this build writes.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub lighting: Lighting,
    pub settings: Settings,
    pub devices: BTreeMap<String, DevicePrefs>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lighting {
    /// Id of the selected effect.
    pub effect: String,
    /// Values picked for each effect's parameters, by effect id. Defaults are not stored.
    pub parameters: BTreeMap<String, rexf::Values>,
    /// How effects play that have no entry in `playback`. It is what older versions used for all.
    #[serde(flatten)]
    pub usual: Playback,
    /// How each effect plays, by effect id, once that has been changed.
    pub playback: BTreeMap<String, Playback>,
    pub paused: bool,
    /// For effects that follow sound.
    pub listen: crate::Listen,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub speed: f64,
    pub brightness: f64,
    pub reverse: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Updates per second; each device is also held to its own limit.
    pub fps: u32,
    /// Keep the engine running when the window closes.
    pub background: bool,
    pub start_at_login: bool,
    pub lifecycle: Lifecycle,
    pub log_level: LogLevel,
    pub appearance: Appearance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// What happens to devices around the edges of the engine's life.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lifecycle {
    pub exit: ExitAction,
    pub shutdown: ExitAction,
    pub sleep: ExitAction,
    pub wake: WakeAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WakeAction {
    #[default]
    Resume,
    /// Leave the device as it woke up until the user turns it on again.
    LeaveAlone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePrefs {
    /// Last seen name, so a disconnected device can still be listed.
    pub name: String,
    pub enabled: bool,
    /// The user accepted that this device's driver is experimental.
    pub accepted_experimental: bool,
    pub brightness: f64,
    /// Multipliers for red, green and blue, `0..=1`.
    pub gain: [f64; 3],
    pub gamma: f64,
    pub order: ChannelOrder,
    pub zones: BTreeMap<String, ZonePrefs>,
    /// Overrides of the application-wide behaviour.
    pub exit: Option<ExitAction>,
    pub shutdown: Option<ExitAction>,
    pub sleep: Option<ExitAction>,
    pub wake: Option<WakeAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZonePrefs {
    pub enabled: bool,
    pub reversed: bool,
    /// LED count of a resizable zone.
    pub leds: Option<usize>,
}

/// The order in which hardware expects the three channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ChannelOrder {
    #[default]
    Rgb,
    Rbg,
    Grb,
    Gbr,
    Brg,
    Bgr,
}

impl ChannelOrder {
    pub const ALL: [(ChannelOrder, &'static str); 6] = [
        (ChannelOrder::Rgb, "RGB"),
        (ChannelOrder::Rbg, "RBG"),
        (ChannelOrder::Grb, "GRB"),
        (ChannelOrder::Gbr, "GBR"),
        (ChannelOrder::Brg, "BRG"),
        (ChannelOrder::Bgr, "BGR"),
    ];

    pub fn arrange(self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        match self {
            ChannelOrder::Rgb => [r, g, b],
            ChannelOrder::Rbg => [r, b, g],
            ChannelOrder::Grb => [g, r, b],
            ChannelOrder::Gbr => [g, b, r],
            ChannelOrder::Brg => [b, r, g],
            ChannelOrder::Bgr => [b, g, r],
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: VERSION,
            lighting: Lighting::default(),
            settings: Settings::default(),
            devices: BTreeMap::new(),
        }
    }
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            effect: "org.conjurergb.neon-shift".into(),
            parameters: BTreeMap::new(),
            usual: Playback::default(),
            playback: BTreeMap::new(),
            paused: false,
            listen: Default::default(),
        }
    }
}

impl Default for Playback {
    fn default() -> Self {
        Playback { speed: 1.0, brightness: 1.0, reverse: false }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fps: 30,
            background: true,
            start_at_login: false,
            lifecycle: Lifecycle::default(),
            log_level: LogLevel::Normal,
            appearance: Appearance::System,
        }
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Lifecycle {
            exit: ExitAction::KeepLast,
            shutdown: ExitAction::TurnOff,
            sleep: ExitAction::TurnOff,
            wake: WakeAction::Resume,
        }
    }
}

impl Default for DevicePrefs {
    fn default() -> Self {
        DevicePrefs {
            name: String::new(),
            enabled: false,
            accepted_experimental: false,
            brightness: 1.0,
            gain: [1.0; 3],
            gamma: 1.0,
            order: ChannelOrder::Rgb,
            zones: BTreeMap::new(),
            exit: None,
            shutdown: None,
            sleep: None,
            wake: None,
        }
    }
}

impl Default for ZonePrefs {
    fn default() -> Self {
        ZonePrefs { enabled: true, reversed: false, leds: None }
    }
}

pub const SPEED: std::ops::RangeInclusive<f64> = 0.1..=4.0;
pub const FPS: std::ops::RangeInclusive<u32> = 5..=60;
pub const GAMMA: std::ops::RangeInclusive<f64> = 0.5..=3.0;

fn within(v: f64, range: std::ops::RangeInclusive<f64>, fallback: f64) -> f64 {
    if v.is_finite() { v.clamp(*range.start(), *range.end()) } else { fallback }
}

impl Playback {
    fn sanitize(&mut self) {
        self.speed = within(self.speed, SPEED, 1.0);
        self.brightness = within(self.brightness, 0.0..=1.0, 1.0);
    }
}

impl Lighting {
    /// How the selected effect plays.
    pub fn now(&self) -> Playback {
        self.playback.get(&self.effect).copied().unwrap_or(self.usual)
    }

    /// Changes how the selected effect plays, and no other. What is usual is not stored.
    pub fn play(&mut self, mut playback: Playback) {
        playback.sanitize();
        if playback == self.usual {
            self.playback.remove(&self.effect);
        } else {
            self.playback.insert(self.effect.clone(), playback);
        }
    }
}

impl DevicePrefs {
    pub fn sanitize(&mut self) {
        self.brightness = within(self.brightness, 0.0..=1.0, 1.0);
        self.gamma = within(self.gamma, GAMMA, 1.0);
        for g in &mut self.gain {
            *g = within(*g, 0.0..=1.0, 1.0);
        }
    }
}

impl Config {
    /// Brings hand-edited or older values back into range.
    pub fn sanitize(&mut self) {
        self.version = VERSION;
        self.lighting.usual.sanitize();
        self.lighting.playback.values_mut().for_each(Playback::sanitize);
        self.settings.fps = self.settings.fps.clamp(*FPS.start(), *FPS.end());
        self.devices.values_mut().for_each(DevicePrefs::sanitize);
    }

    /// Loads the file, or starts from defaults. A file that cannot be used is copied aside first,
    /// so nothing the user had is lost. The second value says what went wrong, if anything did.
    pub fn load(path: &Path) -> (Config, Option<String>) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
            Err(e) => return (Config::default(), Some(format!("cannot read settings: {e}"))),
        };
        let aside = |why: String| {
            let backup = path.with_extension("backup.json");
            Some(match std::fs::copy(path, &backup) {
                Ok(_) => format!("{why}; the old file is kept as {}", backup.display()),
                Err(e) => format!("{why}; it could not be backed up: {e}"),
            })
        };
        match serde_json::from_slice::<Config>(&bytes) {
            Ok(mut config) => {
                let newer = config.version > VERSION;
                let note = newer.then(|| aside("settings come from a newer version".into()));
                config.sanitize();
                (config, note.flatten())
            }
            Err(e) => (Config::default(), aside(format!("settings are damaged ({e})"))),
        }
    }

    /// Replaces the file in one step: a crash leaves either the old file or the new one.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        write_atomic(path, &bytes)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("conjure-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("config.json")
    }

    #[test]
    fn saves_and_loads() {
        let path = scratch("round-trip");
        let mut config = Config::default();
        config.lighting.play(Playback { speed: 2.5, ..Default::default() });
        config.devices.insert("a".into(), DevicePrefs { enabled: true, ..Default::default() });
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config, None));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn each_effect_plays_in_its_own_way() {
        // As older versions wrote it, with one brightness for all effects.
        let old = r#"{"effect":"a","speed":2.0,"brightness":0.5,"reverse":true}"#;
        let mut lighting: Lighting = serde_json::from_str(old).unwrap();
        let usual = Playback { speed: 2.0, brightness: 0.5, reverse: true };
        assert_eq!(lighting.now(), usual);
        let own = Playback { speed: 1.0, brightness: 0.8, reverse: false };
        lighting.play(own);
        lighting = serde_json::from_str(&serde_json::to_string(&lighting).unwrap()).unwrap();
        assert_eq!(lighting.now(), own);
        lighting.effect = "b".into();
        assert_eq!(lighting.now(), usual, "others stay as they were");
        lighting.effect = "a".into();
        lighting.play(usual);
        assert!(lighting.playback.is_empty());
    }

    #[test]
    fn missing_file_is_not_a_problem() {
        assert_eq!(Config::load(&scratch("missing")), (Config::default(), None));
    }

    #[test]
    fn damaged_file_is_kept_aside() {
        let path = scratch("damaged");
        write_atomic(&path, b"{ \"version\": 1, \"ligh").unwrap();
        let (config, problem) = Config::load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("damaged"));
        assert!(path.with_extension("backup.json").exists());
    }

    #[test]
    fn older_and_out_of_range_values_are_repaired() {
        let path = scratch("older");
        write_atomic(&path, br#"{"lighting":{"speed":900},"devices":{"a":{"gamma":-1}}}"#).unwrap();
        let (config, problem) = Config::load(&path);
        assert_eq!(problem, None);
        assert_eq!(config.lighting.now().speed, 4.0);
        assert_eq!(config.devices["a"].gamma, 0.5);
        assert!(!config.devices["a"].enabled, "a device is never enabled by default");
        assert_eq!(config.version, VERSION);
    }
}
