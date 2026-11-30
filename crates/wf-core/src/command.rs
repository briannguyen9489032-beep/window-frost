//! Unified command enum and metadata connecting GUI, config, CLI, and simulation.

use crate::config::{AppConfig, BatteryMode, WeatherPreset, WindMode, WinterTheme};

/// Canonical user and automation commands for Window Frost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    SetPreset(WeatherPreset),
    SetTheme(WinterTheme),
    SetIntensity(f32),
    SetWind(f32),
    SetWindMode(WindMode),
    SetFlakeSize(f32),
    SetSnowDepth(f32),
    SetMeltSpeed(f32),
    SetFrostVignette(f32),
    SetAccumulationEnabled(bool),
    SetIciclesEnabled(bool),
    SetCursorBrushEnabled(bool),
    SetTaskbarSnowEnabled(bool),
    SetDesktopIconsEnabled(bool),
    SetSnowmanEnabled(bool),
    SetSnowplowEnabled(bool),
    SetToysEnabled(bool),
    SetBatteryMode(BatteryMode),
    TriggerSnowplow,
    TriggerSnowman,
    ShakeAllSnow,
    ClearSnow,
    TogglePause,
    SetStartupEnabled(bool),
    SetAutoUpdateCheckEnabled(bool),
    CheckForUpdates,
    OpenSettings,
    OpenReleasePage,
    Quit,
}

/// Side effect requested from the platform desktop host after applying a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAction {
    PersistConfig,
    SetStartup(bool),
    CheckForUpdates,
    OpenSettings,
    OpenReleasePage,
    Quit,
}

/// Outcome returned after applying a [`Command`] to [`AppConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommandOutcome {
    pub config_changed: bool,
    pub host_action: Option<HostAction>,
}

/// Static descriptor for a registered command ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub persistent: bool,
}

/// Full catalog of registered Window Frost commands.
pub const COMMAND_CATALOG: &[CommandMeta] = &[
    CommandMeta {
        id: "preset.set",
        label: "Set Weather Preset",
        persistent: true,
    },
    CommandMeta {
        id: "theme.set",
        label: "Set Winter Theme",
        persistent: true,
    },
    CommandMeta {
        id: "snow.intensity",
        label: "Set Snowfall Intensity",
        persistent: true,
    },
    CommandMeta {
        id: "snow.wind",
        label: "Set Wind Strength",
        persistent: true,
    },
    CommandMeta {
        id: "snow.wind_mode",
        label: "Set Wind Mode",
        persistent: true,
    },
    CommandMeta {
        id: "snow.flake_size",
        label: "Set Snowflake Size",
        persistent: true,
    },
    CommandMeta {
        id: "snow.depth",
        label: "Set Snow Depth",
        persistent: true,
    },
    CommandMeta {
        id: "snow.melt_speed",
        label: "Set Snow Melt Speed",
        persistent: true,
    },
    CommandMeta {
        id: "frost.vignette",
        label: "Set Corner Frost Intensity",
        persistent: true,
    },
    CommandMeta {
        id: "feature.accumulation",
        label: "Toggle Window Accumulation",
        persistent: true,
    },
    CommandMeta {
        id: "feature.icicles",
        label: "Toggle Under-Window Icicles",
        persistent: true,
    },
    CommandMeta {
        id: "feature.cursor_brush",
        label: "Toggle Cursor Snow Brush",
        persistent: true,
    },
    CommandMeta {
        id: "feature.taskbar_snow",
        label: "Toggle Taskbar Snow",
        persistent: true,
    },
    CommandMeta {
        id: "feature.desktop_icons",
        label: "Toggle Desktop Icon Snow",
        persistent: true,
    },
    CommandMeta {
        id: "feature.snowman",
        label: "Toggle Taskbar Snowman",
        persistent: true,
    },
    CommandMeta {
        id: "feature.snowplow",
        label: "Toggle Taskbar Snowplow",
        persistent: true,
    },
    CommandMeta {
        id: "feature.toys",
        label: "Toggle Winter Toys",
        persistent: true,
    },
    CommandMeta {
        id: "power.battery_mode",
        label: "Set Battery Mode",
        persistent: true,
    },
    CommandMeta {
        id: "toy.snowplow",
        label: "Send Snowplow Now",
        persistent: false,
    },
    CommandMeta {
        id: "toy.snowman",
        label: "Build Snowman Now",
        persistent: false,
    },
    CommandMeta {
        id: "snow.shake_all",
        label: "Shake All Snow Loose",
        persistent: false,
    },
    CommandMeta {
        id: "snow.clear",
        label: "Clear All Snow",
        persistent: false,
    },
    CommandMeta {
        id: "app.toggle_pause",
        label: "Pause or Resume Snowfall",
        persistent: false,
    },
    CommandMeta {
        id: "app.startup",
        label: "Launch at Windows Startup",
        persistent: true,
    },
    CommandMeta {
        id: "app.auto_update_check",
        label: "Automatically Check for Updates",
        persistent: true,
    },
    CommandMeta {
        id: "app.check_updates",
        label: "Check for Updates",
        persistent: false,
    },
    CommandMeta {
        id: "app.open_settings",
        label: "Open Settings",
        persistent: false,
    },
    CommandMeta {
        id: "app.open_release_page",
        label: "Open Releases Page",
        persistent: false,
    },
    CommandMeta {
        id: "app.quit",
        label: "Quit Window Frost",
        persistent: false,
    },
];

impl Command {
    /// Returns the canonical command metadata entry.
    pub const fn meta(self) -> &'static CommandMeta {
        let idx = match self {
            Self::SetPreset(_) => 0,
            Self::SetTheme(_) => 1,
            Self::SetIntensity(_) => 2,
            Self::SetWind(_) => 3,
            Self::SetWindMode(_) => 4,
            Self::SetFlakeSize(_) => 5,
            Self::SetSnowDepth(_) => 6,
            Self::SetMeltSpeed(_) => 7,
            Self::SetFrostVignette(_) => 8,
            Self::SetAccumulationEnabled(_) => 9,
            Self::SetIciclesEnabled(_) => 10,
            Self::SetCursorBrushEnabled(_) => 11,
            Self::SetTaskbarSnowEnabled(_) => 12,
            Self::SetDesktopIconsEnabled(_) => 13,
            Self::SetSnowmanEnabled(_) => 14,
            Self::SetSnowplowEnabled(_) => 15,
            Self::SetToysEnabled(_) => 16,
            Self::SetBatteryMode(_) => 17,
            Self::TriggerSnowplow => 18,
            Self::TriggerSnowman => 19,
            Self::ShakeAllSnow => 20,
            Self::ClearSnow => 21,
            Self::TogglePause => 22,
            Self::SetStartupEnabled(_) => 23,
            Self::SetAutoUpdateCheckEnabled(_) => 24,
            Self::CheckForUpdates => 25,
            Self::OpenSettings => 26,
            Self::OpenReleasePage => 27,
            Self::Quit => 28,
        };
        &COMMAND_CATALOG[idx]
    }
}

impl AppConfig {
    /// Applies a [`Command`] to the persisted config state and reports required host actions.
    pub fn apply_command(&mut self, cmd: Command) -> CommandOutcome {
        match cmd {
            Command::SetPreset(preset) => {
                let next_intensity = preset.default_intensity();
                let next_wind = preset.default_wind();
                let next_wind_mode = preset.default_wind_mode();
                let changed = self.preset != preset
                    || (self.intensity - next_intensity).abs() > f32::EPSILON
                    || (self.wind - next_wind).abs() > f32::EPSILON
                    || self.wind_mode != next_wind_mode;
                self.preset = preset;
                self.intensity = next_intensity;
                self.wind = next_wind;
                self.wind_mode = next_wind_mode;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetTheme(theme) => {
                let changed = self.theme != theme;
                self.theme = theme;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetIntensity(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(0.0, 1.0);
                let changed = (self.intensity - clamped).abs() > f32::EPSILON;
                self.intensity = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetWind(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(-1.0, 1.0);
                let changed = (self.wind - clamped).abs() > f32::EPSILON;
                self.wind = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetWindMode(mode) => {
                let changed = self.wind_mode != mode;
                self.wind_mode = mode;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetFlakeSize(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(0.5, 2.0);
                let changed = (self.flake_size - clamped).abs() > f32::EPSILON;
                self.flake_size = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetSnowDepth(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(0.3, 2.0);
                let changed = (self.snow_depth - clamped).abs() > f32::EPSILON;
                self.snow_depth = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetMeltSpeed(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(0.0, 2.0);
                let changed = (self.melt_speed - clamped).abs() > f32::EPSILON;
                self.melt_speed = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetFrostVignette(value) => {
                if !value.is_finite() {
                    return CommandOutcome::default();
                }
                let clamped = value.clamp(0.0, 1.0);
                let changed = (self.frost_vignette - clamped).abs() > f32::EPSILON;
                self.frost_vignette = clamped;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetAccumulationEnabled(enabled) => {
                let changed = self.accumulation_enabled != enabled;
                self.accumulation_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetIciclesEnabled(enabled) => {
                let changed = self.icicles_enabled != enabled;
                self.icicles_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetCursorBrushEnabled(enabled) => {
                let changed = self.cursor_brush_enabled != enabled;
                self.cursor_brush_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetTaskbarSnowEnabled(enabled) => {
                let changed = self.taskbar_snow_enabled != enabled;
                self.taskbar_snow_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetDesktopIconsEnabled(enabled) => {
                let changed = self.desktop_icons_enabled != enabled;
                self.desktop_icons_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetSnowmanEnabled(enabled) => {
                let next_toys = enabled || self.snowplow_enabled;
                let changed = self.snowman_enabled != enabled || self.toys_enabled != next_toys;
                self.snowman_enabled = enabled;
                self.toys_enabled = next_toys;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetSnowplowEnabled(enabled) => {
                let next_toys = self.snowman_enabled || enabled;
                let changed = self.snowplow_enabled != enabled || self.toys_enabled != next_toys;
                self.snowplow_enabled = enabled;
                self.toys_enabled = next_toys;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetToysEnabled(enabled) => {
                let changed = self.toys_enabled != enabled
                    || self.snowman_enabled != enabled
                    || self.snowplow_enabled != enabled;
                self.toys_enabled = enabled;
                self.snowman_enabled = enabled;
                self.snowplow_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetBatteryMode(mode) => {
                let changed = self.battery_mode != mode;
                self.battery_mode = mode;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::SetStartupEnabled(enabled) => {
                let changed = self.startup_enabled != enabled;
                self.startup_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: Some(HostAction::SetStartup(enabled)),
                }
            }
            Command::SetAutoUpdateCheckEnabled(enabled) => {
                let changed = self.auto_update_check_enabled != enabled;
                self.auto_update_check_enabled = enabled;
                CommandOutcome {
                    config_changed: changed,
                    host_action: changed.then_some(HostAction::PersistConfig),
                }
            }
            Command::CheckForUpdates => CommandOutcome {
                config_changed: false,
                host_action: Some(HostAction::CheckForUpdates),
            },
            Command::TriggerSnowplow
            | Command::TriggerSnowman
            | Command::ShakeAllSnow
            | Command::ClearSnow
            | Command::TogglePause => CommandOutcome::default(),
            Command::OpenSettings => CommandOutcome {
                config_changed: false,
                host_action: Some(HostAction::OpenSettings),
            },
            Command::OpenReleasePage => CommandOutcome {
                config_changed: false,
                host_action: Some(HostAction::OpenReleasePage),
            },
            Command::Quit => CommandOutcome {
                config_changed: false,
                host_action: Some(HostAction::Quit),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMAND_CATALOG, Command, HostAction};
    use crate::config::{AppConfig, BatteryMode, WeatherPreset, WindMode, WinterTheme};

    #[test]
    fn command_catalog_covers_all_variants() {
        let samples = [
            Command::SetPreset(WeatherPreset::Blizzard),
            Command::SetTheme(WinterTheme::ArcticAurora),
            Command::SetIntensity(0.7),
            Command::SetWind(-0.2),
            Command::SetWindMode(WindMode::Swirling),
            Command::SetFlakeSize(1.5),
            Command::SetSnowDepth(1.6),
            Command::SetMeltSpeed(0.5),
            Command::SetFrostVignette(0.4),
            Command::SetAccumulationEnabled(false),
            Command::SetIciclesEnabled(false),
            Command::SetCursorBrushEnabled(false),
            Command::SetTaskbarSnowEnabled(false),
            Command::SetDesktopIconsEnabled(false),
            Command::SetSnowmanEnabled(false),
            Command::SetSnowplowEnabled(false),
            Command::SetToysEnabled(false),
            Command::SetBatteryMode(BatteryMode::Full),
            Command::TriggerSnowplow,
            Command::TriggerSnowman,
            Command::ShakeAllSnow,
            Command::ClearSnow,
            Command::TogglePause,
            Command::SetStartupEnabled(true),
            Command::SetAutoUpdateCheckEnabled(false),
            Command::CheckForUpdates,
            Command::OpenSettings,
            Command::OpenReleasePage,
            Command::Quit,
        ];
        assert_eq!(samples.len(), COMMAND_CATALOG.len());
        for (idx, cmd) in samples.iter().enumerate() {
            assert_eq!(cmd.meta().id, COMMAND_CATALOG[idx].id);
        }
    }

    #[test]
    fn apply_command_updates_config_and_rejects_non_finite() {
        let mut cfg = AppConfig::default();

        let preset_out = cfg.apply_command(Command::SetPreset(WeatherPreset::Blizzard));
        assert!(preset_out.config_changed);
        assert_eq!(preset_out.host_action, Some(HostAction::PersistConfig));
        assert_eq!(cfg.intensity, WeatherPreset::Blizzard.default_intensity());
        assert_eq!(cfg.wind, WeatherPreset::Blizzard.default_wind());
        assert_eq!(cfg.wind_mode, WindMode::Swirling);

        let calm_mode = cfg.apply_command(Command::SetWindMode(WindMode::Calm));
        assert!(calm_mode.config_changed);
        assert_eq!(calm_mode.host_action, Some(HostAction::PersistConfig));
        assert_eq!(cfg.wind_mode, WindMode::Calm);

        let nan_out = cfg.apply_command(Command::SetIntensity(f32::NAN));
        assert!(!nan_out.config_changed);
        assert_eq!(nan_out.host_action, None);
        assert_eq!(cfg.intensity, WeatherPreset::Blizzard.default_intensity());

        let inf_wind = cfg.apply_command(Command::SetWind(f32::INFINITY));
        assert!(!inf_wind.config_changed);
        assert_eq!(cfg.wind, WeatherPreset::Blizzard.default_wind());

        let startup = cfg.apply_command(Command::SetStartupEnabled(true));
        assert!(startup.config_changed);
        assert_eq!(startup.host_action, Some(HostAction::SetStartup(true)));

        let updates = cfg.apply_command(Command::OpenReleasePage);
        assert!(!updates.config_changed);
        assert_eq!(updates.host_action, Some(HostAction::OpenReleasePage));

        let check_updates = cfg.apply_command(Command::CheckForUpdates);
        assert!(!check_updates.config_changed);
        assert_eq!(check_updates.host_action, Some(HostAction::CheckForUpdates));

        let auto_off = cfg.apply_command(Command::SetAutoUpdateCheckEnabled(false));
        assert!(auto_off.config_changed);
        assert_eq!(auto_off.host_action, Some(HostAction::PersistConfig));
        assert!(!cfg.auto_update_check_enabled);

        let quit = cfg.apply_command(Command::Quit);
        assert!(!quit.config_changed);
        assert_eq!(quit.host_action, Some(HostAction::Quit));

        let desktop_icons = cfg.apply_command(Command::SetDesktopIconsEnabled(false));
        assert!(desktop_icons.config_changed);
        assert_eq!(desktop_icons.host_action, Some(HostAction::PersistConfig));
        assert!(!cfg.desktop_icons_enabled);

        let snowman_off = cfg.apply_command(Command::SetSnowmanEnabled(false));
        assert!(snowman_off.config_changed);
        assert!(!cfg.snowman_enabled);
        assert!(cfg.snowplow_enabled);
        assert!(cfg.toys_enabled);

        let plow_off = cfg.apply_command(Command::SetSnowplowEnabled(false));
        assert!(plow_off.config_changed);
        assert!(!cfg.snowplow_enabled);
        assert!(!cfg.toys_enabled);

        let toys_on = cfg.apply_command(Command::SetToysEnabled(true));
        assert!(toys_on.config_changed);
        assert!(cfg.toys_enabled);
        assert!(cfg.snowman_enabled);
        assert!(cfg.snowplow_enabled);
    }
}
