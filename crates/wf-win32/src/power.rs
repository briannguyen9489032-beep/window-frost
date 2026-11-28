//! System AC/battery power sampling and snowfall throttling policy.

use wf_core::BatteryMode;

/// Snapshot of system AC/battery and Windows Battery Saver state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PowerState {
    pub on_battery: bool,
    pub battery_saver: bool,
    pub battery_percent: Option<u8>,
}

/// Effective snowfall execution scale derived from [`PowerState`] and [`BatteryMode`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerThrottle {
    pub paused: bool,
    pub fps_scale: f32,
    pub density_scale: f32,
}

impl Default for PowerThrottle {
    fn default() -> Self {
        Self {
            paused: false,
            fps_scale: 1.0,
            density_scale: 1.0,
        }
    }
}

/// Decodes raw `SYSTEM_POWER_STATUS` byte fields into a [`PowerState`].
pub(crate) const fn power_state_from_raw(
    ac_line_status: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
) -> PowerState {
    let on_battery = ac_line_status == 0;
    let battery_saver = (system_status_flag & 1) != 0;
    let battery_percent = if battery_life_percent <= 100 {
        Some(battery_life_percent)
    } else {
        None
    };
    PowerState {
        on_battery,
        battery_saver,
        battery_percent,
    }
}

/// Samples the current Windows AC/battery/Battery Saver state via `GetSystemPowerStatus`.
#[cfg(windows)]
pub fn sample_power_state() -> PowerState {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid stack-allocated `SYSTEM_POWER_STATUS` exclusively
    // borrowed mutably for the duration of `GetSystemPowerStatus`.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return PowerState::default();
    }

    power_state_from_raw(
        status.ACLineStatus,
        status.BatteryLifePercent,
        status.SystemStatusFlag,
    )
}

/// Non-Windows stub returning AC-powered defaults.
#[cfg(not(windows))]
pub fn sample_power_state() -> PowerState {
    PowerState::default()
}

/// Computes the effective pause and frame-rate/density scales for `state` under `mode`.
pub const fn effective_throttle(state: PowerState, mode: BatteryMode) -> PowerThrottle {
    match mode {
        BatteryMode::Full => PowerThrottle {
            paused: false,
            fps_scale: 1.0,
            density_scale: 1.0,
        },
        BatteryMode::PauseOnBattery => {
            if state.on_battery {
                PowerThrottle {
                    paused: true,
                    fps_scale: 0.0,
                    density_scale: 0.0,
                }
            } else {
                PowerThrottle {
                    paused: false,
                    fps_scale: 1.0,
                    density_scale: 1.0,
                }
            }
        }
        BatteryMode::AutoThrottle => {
            if state.battery_saver {
                PowerThrottle {
                    paused: false,
                    fps_scale: 0.35,
                    density_scale: 0.50,
                }
            } else if state.on_battery {
                PowerThrottle {
                    paused: false,
                    fps_scale: 0.50,
                    density_scale: 0.75,
                }
            } else {
                PowerThrottle {
                    paused: false,
                    fps_scale: 1.0,
                    density_scale: 1.0,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use wf_core::BatteryMode;

    use super::{PowerState, effective_throttle, power_state_from_raw};

    #[test]
    fn raw_power_status_decodes_ac_battery_saver_and_unknown() {
        let ac = power_state_from_raw(1, 255, 0);
        assert!(!ac.on_battery);
        assert!(!ac.battery_saver);
        assert_eq!(ac.battery_percent, None);

        let battery = power_state_from_raw(0, 64, 0);
        assert!(battery.on_battery);
        assert!(!battery.battery_saver);
        assert_eq!(battery.battery_percent, Some(64));

        let saver = power_state_from_raw(0, 18, 1);
        assert!(saver.on_battery);
        assert!(saver.battery_saver);
        assert_eq!(saver.battery_percent, Some(18));

        let unknown_ac = power_state_from_raw(255, 255, 0);
        assert!(!unknown_ac.on_battery);
        assert_eq!(unknown_ac.battery_percent, None);
    }

    #[test]
    fn effective_throttle_matrix_across_states_and_modes() {
        let ac = PowerState {
            on_battery: false,
            battery_saver: false,
            battery_percent: None,
        };
        let battery = PowerState {
            on_battery: true,
            battery_saver: false,
            battery_percent: Some(60),
        };
        let battery_saver = PowerState {
            on_battery: true,
            battery_saver: true,
            battery_percent: Some(15),
        };

        // BatteryMode::Full is always unpaused at 1.0/1.0.
        for state in [ac, battery, battery_saver] {
            let t = effective_throttle(state, BatteryMode::Full);
            assert!(!t.paused);
            assert_eq!(t.fps_scale, 1.0);
            assert_eq!(t.density_scale, 1.0);
        }

        // BatteryMode::PauseOnBattery runs full on AC and pauses on battery / battery saver.
        let pause_ac = effective_throttle(ac, BatteryMode::PauseOnBattery);
        assert!(!pause_ac.paused);
        assert_eq!(pause_ac.fps_scale, 1.0);
        assert_eq!(pause_ac.density_scale, 1.0);

        for state in [battery, battery_saver] {
            let t = effective_throttle(state, BatteryMode::PauseOnBattery);
            assert!(t.paused);
            assert_eq!(t.fps_scale, 0.0);
            assert_eq!(t.density_scale, 0.0);
        }

        // BatteryMode::AutoThrottle scales down on battery and further on battery saver.
        let auto_ac = effective_throttle(ac, BatteryMode::AutoThrottle);
        assert!(!auto_ac.paused);
        assert_eq!(auto_ac.fps_scale, 1.0);
        assert_eq!(auto_ac.density_scale, 1.0);

        let auto_bat = effective_throttle(battery, BatteryMode::AutoThrottle);
        assert!(!auto_bat.paused);
        assert!(auto_bat.fps_scale > 0.0 && auto_bat.fps_scale < 1.0);
        assert!(auto_bat.density_scale > 0.0 && auto_bat.density_scale < 1.0);

        let auto_saver = effective_throttle(battery_saver, BatteryMode::AutoThrottle);
        assert!(!auto_saver.paused);
        assert!(auto_saver.fps_scale > 0.0 && auto_saver.fps_scale <= auto_bat.fps_scale);
        assert!(
            auto_saver.density_scale > 0.0 && auto_saver.density_scale <= auto_bat.density_scale
        );
        assert!(auto_saver.fps_scale < 1.0 && auto_saver.density_scale < 1.0);
    }

    #[cfg(windows)]
    #[test]
    fn sample_power_state_smoke_test() {
        let state = super::sample_power_state();
        if let Some(pct) = state.battery_percent {
            assert!(pct <= 100);
        }
    }
}
