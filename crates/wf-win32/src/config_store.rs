//! Atomic JSON configuration persistence for Window Frost.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use wf_core::AppConfig;

use crate::error::Win32Error;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Persists and loads [`AppConfig`] at `%APPDATA%\WindowFrost\config.json` or a custom path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigStore {
    path: PathBuf,
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigStore {
    /// Creates a store targeting [`ConfigStore::default_path`].
    pub fn new() -> Self {
        Self::with_path(Self::default_path())
    }

    /// Creates a store targeting an explicit file path (useful for tests).
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the path managed by this store.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Resolves `%APPDATA%\WindowFrost\config.json` with environment fallbacks.
    pub fn default_path() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata)
                .join("WindowFrost")
                .join("config.json");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("WindowFrost")
                .join("config.json");
        }
        PathBuf::from("WindowFrost").join("config.json")
    }

    /// Loads configuration from disk, returning [`AppConfig::default`] when missing or malformed.
    pub fn load(&self) -> AppConfig {
        match fs::read_to_string(&self.path) {
            Ok(raw) => AppConfig::from_json(&raw),
            Err(_) => AppConfig::default(),
        }
    }

    /// Atomically writes `cfg` using a same-directory temp file, `sync_all()`, and rename.
    ///
    /// Returns `Err(Win32Error)` non-fatally if the target directory or file is read-only or
    /// otherwise cannot be written.
    pub fn save(&self, cfg: &AppConfig) -> Result<(), Win32Error> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));

        fs::create_dir_all(parent).map_err(|err| io_error("create config directory", err))?;

        let (tmp_path, mut tmp_file) = create_unique_temp_file(parent, &self.path)?;
        let encoded = cfg.to_json();

        let write_res = tmp_file
            .write_all(encoded.as_bytes())
            .and_then(|()| tmp_file.flush())
            .and_then(|()| tmp_file.sync_all());

        // Close the file handle before renaming so Windows does not reject the replacement.
        drop(tmp_file);

        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_error("write temporary config file", err));
        }

        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_error("replace config file", err));
        }

        Ok(())
    }
}

fn create_unique_temp_file(
    parent: &Path,
    target: &Path,
) -> Result<(PathBuf, fs::File), Win32Error> {
    let base_name = target
        .file_name()
        .unwrap_or_else(|| OsStr::new("config.json"))
        .to_string_lossy();
    let pid = std::process::id();

    for _ in 0..16 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("{base_name}.tmp.{pid}.{seq}");
        let tmp_path = parent.join(tmp_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_error("create temporary config file", err)),
        }
    }

    Err(Win32Error::new(
        "create temporary config file",
        "exhausted unique temporary filename attempts",
    ))
}

fn io_error(context: &'static str, err: std::io::Error) -> Win32Error {
    match err.raw_os_error() {
        Some(code) => Win32Error::from_code(context, code as u32, err.to_string()),
        None => Win32Error::new(context, err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use wf_core::{AppConfig, BatteryMode, CONFIG_SCHEMA_VERSION, WeatherPreset};

    use super::ConfigStore;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "wf_win32_cfg_{label}_{}_{}",
                std::process::id(),
                seq
            ));
            fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn default_path_ends_with_window_frost_config_json() {
        let path = ConfigStore::default_path();
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("config.json")
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str()),
            Some("WindowFrost")
        );
    }

    #[test]
    fn atomic_round_trip_and_overwrite_leave_no_temp_files() {
        let guard = TempDirGuard::new("roundtrip");
        let cfg_path = guard.0.join("nested").join("config.json");
        let store = ConfigStore::with_path(cfg_path.clone());

        let initial = AppConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            preset: WeatherPreset::WinterStorm,
            intensity: 0.77,
            wind: -0.25,
            accumulation_enabled: true,
            icicles_enabled: false,
            cursor_brush_enabled: true,
            taskbar_snow_enabled: false,
            toys_enabled: true,
            startup_enabled: true,
            battery_mode: BatteryMode::PauseOnBattery,
            ..AppConfig::default()
        };
        store.save(&initial).expect("initial save should succeed");

        let loaded = store.load();
        assert_eq!(loaded.preset, initial.preset);
        assert!((loaded.intensity - initial.intensity).abs() < 0.001);
        assert!((loaded.wind - initial.wind).abs() < 0.001);
        assert_eq!(loaded.icicles_enabled, initial.icicles_enabled);
        assert_eq!(loaded.taskbar_snow_enabled, initial.taskbar_snow_enabled);
        assert_eq!(loaded.startup_enabled, initial.startup_enabled);
        assert_eq!(loaded.battery_mode, initial.battery_mode);

        let updated = AppConfig {
            preset: WeatherPreset::Blizzard,
            intensity: 0.95,
            battery_mode: BatteryMode::Full,
            ..initial
        };
        store.save(&updated).expect("overwrite save should succeed");
        let reloaded = store.load();
        assert_eq!(reloaded.preset, WeatherPreset::Blizzard);
        assert!((reloaded.intensity - 0.95).abs() < 0.001);
        assert_eq!(reloaded.battery_mode, BatteryMode::Full);

        let entries: Vec<_> = fs::read_dir(cfg_path.parent().expect("parent exists"))
            .expect("read config dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["config.json".to_string()]);
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_default() {
        let guard = TempDirGuard::new("corrupt");
        let missing = ConfigStore::with_path(guard.0.join("missing.json"));
        assert_eq!(missing.load(), AppConfig::default());

        let corrupt_path = guard.0.join("config.json");
        fs::write(&corrupt_path, "{ not valid json !!!").expect("write corrupt file");
        let corrupt = ConfigStore::with_path(corrupt_path.clone());
        assert_eq!(corrupt.load(), AppConfig::default());

        fs::write(
            &corrupt_path,
            r#"{"schema_version": 999, "preset": "blizzard"}"#,
        )
        .expect("write unsupported schema file");
        assert_eq!(corrupt.load(), AppConfig::default());
    }

    #[test]
    fn save_returns_non_fatal_error_on_unwritable_path() {
        let guard = TempDirGuard::new("readonly");

        // Parent path is an existing regular file so directory creation fails on all platforms.
        let blocking_file = guard.0.join("not_a_dir");
        fs::write(&blocking_file, b"occupied").expect("create blocking file");
        let bad_store = ConfigStore::with_path(blocking_file.join("config.json"));
        assert!(bad_store.save(&AppConfig::default()).is_err());

        // Existing read-only destination file cannot be overwritten.
        let ro_path = guard.0.join("readonly_config.json");
        let original = AppConfig {
            preset: WeatherPreset::LightFlurry,
            ..AppConfig::default()
        };
        let ro_store = ConfigStore::with_path(ro_path.clone());
        ro_store.save(&original).expect("seed writable file");

        let original_perms = fs::metadata(&ro_path).expect("metadata").permissions();
        let mut perms = original_perms.clone();
        perms.set_readonly(true);
        fs::set_permissions(&ro_path, perms).expect("mark readonly");

        let attempt = ro_store.save(&AppConfig {
            preset: WeatherPreset::Blizzard,
            ..AppConfig::default()
        });
        assert!(
            attempt.is_err(),
            "saving over read-only target should return Err"
        );
        assert_eq!(ro_store.load().preset, WeatherPreset::LightFlurry);

        // Restore original permissions so TempDirGuard cleanup succeeds cleanly.
        let _ = fs::set_permissions(&ro_path, original_perms);
    }
}
