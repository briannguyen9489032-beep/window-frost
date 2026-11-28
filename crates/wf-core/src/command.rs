//! Unified command enum and metadata connecting GUI, config, CLI, and simulation.

use crate::config::{AppConfig, BatteryMode, WeatherPreset};

/// Canonical user and automation commands for Window Frost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    SetPreset(WeatherPreset),
    SetIntensity(f32),
    SetWind(f32),
    SetAccumulationEnabled(bool),
    SetIciclesEnabled(bool),
    SetCursorBrushEnabled(bool),
    SetTaskbarSnowEnabled(bool),
    SetToysEnabled(bool),
    SetBatteryMode(BatteryMode),
    ClearSnow,
    TogglePause,
    SetStartupEnabled(bool),
    OpenSettings,
    Quit,
}

/// Side effect requested from the platform desktop host after applying a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAction {
    PersistConfig,
    SetStartup(bool),
    OpenSettings,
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
        id: "app.open_settings",
        label: "Open Settings",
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
            Self::SetIntensity(_) => 1,
            Self::SetWind(_) => 2,
            Self::SetAccumulationEnabled(_) => 3,
            Self::SetIciclesEnabled(_) => 4,
            Self::SetCursorBrushEnabled(_) => 5,
            Self::SetTaskbarSnowEnabled(_) => 6,
            Self::SetToysEnabled(_) => 7,
            Self::SetBatteryMode(_) => 8,
            Self::ClearSnow => 9,
            Self::TogglePause => 10,
            Self::SetStartupEnabled(_) => 11,
            Self::OpenSettings => 12,
            Self::Quit => 13,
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
                let changed = self.preset != preset
                    || (self.intensity - next_intensity).abs() > f32::EPSILON
                    || (self.wind - next_wind).abs() > f32::EPSILON;
                self.preset = preset;
                self.intensity = next_intensity;
                self.wind = next_wind;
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
            Command::SetToysEnabled(enabled) => {
                let changed = self.toys_enabled != enabled;
                self.toys_enabled = enabled;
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
            Command::ClearSnow | Command::TogglePause => CommandOutcome::default(),
            Command::OpenSettings => CommandOutcome {
                config_changed: false,
                host_action: Some(HostAction::OpenSettings),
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
    use crate::config::{AppConfig, BatteryMode, WeatherPreset};

    #[test]
    fn command_catalog_covers_all_variants() {
        let samples = [
            Command::SetPreset(WeatherPreset::Blizzard),
            Command::SetIntensity(0.7),
            Command::SetWind(-0.2),
            Command::SetAccumulationEnabled(false),
            Command::SetIciclesEnabled(false),
            Command::SetCursorBrushEnabled(false),
            Command::SetTaskbarSnowEnabled(false),
            Command::SetToysEnabled(false),
            Command::SetBatteryMode(BatteryMode::Full),
            Command::ClearSnow,
            Command::TogglePause,
            Command::SetStartupEnabled(true),
            Command::OpenSettings,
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

        let quit = cfg.apply_command(Command::Quit);
        assert!(!quit.config_changed);
        assert_eq!(quit.host_action, Some(HostAction::Quit));
    }
}
