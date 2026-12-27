//! Where files live.

use std::path::PathBuf;

/// Environment variable that moves every file, and the IPC endpoint, somewhere else.
pub const HOME_VARIABLE: &str = "CONJURE_HOME";

#[derive(Debug, Clone)]
pub struct Paths {
    /// Settings and imported effects.
    pub config: PathBuf,
    /// Logs.
    pub data: PathBuf,
    /// Set when [`HOME_VARIABLE`] is in use, to keep that instance apart from the normal one.
    pub instance: Option<String>,
}

impl Paths {
    pub fn discover() -> Result<Self, String> {
        if let Some(home) = std::env::var_os(HOME_VARIABLE).filter(|v| !v.is_empty()) {
            let home = std::path::absolute(&home).map_err(|e| format!("{HOME_VARIABLE}: {e}"))?;
            let instance = format!("{:016x}", stable_hash(&home.to_string_lossy().to_lowercase()));
            return Ok(Paths { config: home.clone(), data: home, instance: Some(instance) });
        }
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let (config, data) = if cfg!(windows) {
            (var("APPDATA"), var("LOCALAPPDATA"))
        } else if cfg!(target_os = "macos") {
            let support = var("HOME").map(|h| h.join("Library/Application Support"));
            (support.clone(), support)
        } else {
            let home = |dir: &str| var("HOME").map(|h| h.join(dir));
            (
                var("XDG_CONFIG_HOME").or_else(|| home(".config")),
                var("XDG_STATE_HOME").or_else(|| home(".local/state")),
            )
        };
        match (config, data) {
            (Some(c), Some(d)) => Ok(Paths {
                config: c.join("ConjureRGB"),
                data: d.join("ConjureRGB"),
                instance: None,
            }),
            _ => Err("cannot find the user's configuration directory".into()),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.json")
    }

    pub fn effects_dir(&self) -> PathBuf {
        self.config.join("effects")
    }

    pub fn log_file(&self) -> PathBuf {
        self.data.join("engine.log")
    }
}

/// FNV-1a. Used where a hash ends up in a file or a name and must not change between versions.
pub fn stable_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}
