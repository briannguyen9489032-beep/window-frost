//! Validated configuration schema, weather presets, and pure-Rust JSON codec.

use std::borrow::Cow;

/// Current persisted configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Built-in snowfall intensity and wind presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WeatherPreset {
    LightFlurry,
    #[default]
    GentleSnow,
    WinterStorm,
    Blizzard,
}

impl WeatherPreset {
    /// All presets in menu/UI display order.
    pub const ALL: [WeatherPreset; 4] = [
        WeatherPreset::LightFlurry,
        WeatherPreset::GentleSnow,
        WeatherPreset::WinterStorm,
        WeatherPreset::Blizzard,
    ];

    /// Stable machine identifier used in JSON persistence and CLI arguments.
    pub const fn id(self) -> &'static str {
        match self {
            Self::LightFlurry => "light_flurry",
            Self::GentleSnow => "gentle_snow",
            Self::WinterStorm => "winter_storm",
            Self::Blizzard => "blizzard",
        }
    }

    /// Human-readable English label for UI controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::LightFlurry => "Light Flurry",
            Self::GentleSnow => "Gentle Snow",
            Self::WinterStorm => "Winter Storm",
            Self::Blizzard => "Blizzard",
        }
    }

    /// Parses a preset identifier, returning `None` for unknown values.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "light_flurry" => Some(Self::LightFlurry),
            "gentle_snow" => Some(Self::GentleSnow),
            "winter_storm" => Some(Self::WinterStorm),
            "blizzard" => Some(Self::Blizzard),
            _ => None,
        }
    }

    /// Normalized default intensity in `[0.0, 1.0]`.
    pub const fn default_intensity(self) -> f32 {
        match self {
            Self::LightFlurry => 0.25,
            Self::GentleSnow => 0.50,
            Self::WinterStorm => 0.78,
            Self::Blizzard => 1.00,
        }
    }

    /// Normalized default horizontal wind in `[-1.0, 1.0]`.
    pub const fn default_wind(self) -> f32 {
        match self {
            Self::LightFlurry => 0.05,
            Self::GentleSnow => 0.12,
            Self::WinterStorm => 0.45,
            Self::Blizzard => 0.80,
        }
    }

    /// Default [`WindMode`] paired with this weather preset.
    pub const fn default_wind_mode(self) -> WindMode {
        match self {
            Self::LightFlurry => WindMode::Calm,
            Self::GentleSnow => WindMode::Steady,
            Self::WinterStorm => WindMode::Gusty,
            Self::Blizzard => WindMode::Swirling,
        }
    }
}

/// Qualitative wind turbulence and gust behavior mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WindMode {
    Calm,
    Steady,
    #[default]
    Gusty,
    Swirling,
}

impl WindMode {
    /// All wind modes in menu/UI display order.
    pub const ALL: [WindMode; 4] = [
        WindMode::Calm,
        WindMode::Steady,
        WindMode::Gusty,
        WindMode::Swirling,
    ];

    /// Stable machine identifier used in JSON persistence and CLI arguments.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Steady => "steady",
            Self::Gusty => "gusty",
            Self::Swirling => "swirling",
        }
    }

    /// Human-readable English label for UI controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Calm => "Calm",
            Self::Steady => "Steady Breeze",
            Self::Gusty => "Gusty Squall",
            Self::Swirling => "Swirling Blizzard",
        }
    }

    /// Parses a wind mode identifier, returning `None` for unknown values.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "calm" => Some(Self::Calm),
            "steady" => Some(Self::Steady),
            "gusty" => Some(Self::Gusty),
            "swirling" => Some(Self::Swirling),
            _ => None,
        }
    }
}

/// Power-saving policy when running on battery power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BatteryMode {
    #[default]
    AutoThrottle,
    PauseOnBattery,
    Full,
}

impl BatteryMode {
    /// Stable machine identifier used in JSON persistence.
    pub const fn id(self) -> &'static str {
        match self {
            Self::AutoThrottle => "auto_throttle",
            Self::PauseOnBattery => "pause_on_battery",
            Self::Full => "full",
        }
    }

    /// Parses a battery mode identifier, returning `None` for unknown values.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "auto_throttle" => Some(Self::AutoThrottle),
            "pause_on_battery" => Some(Self::PauseOnBattery),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
}

/// Visual color & atmosphere theme for snowflakes, drifts, icicles, and corner frost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WinterTheme {
    #[default]
    ClassicFrost,
    ArcticAurora,
    MoonlitSilver,
    CozyHearth,
    HolidaySparkle,
}

impl WinterTheme {
    /// All themes in menu/UI display order.
    pub const ALL: [WinterTheme; 5] = [
        WinterTheme::ClassicFrost,
        WinterTheme::ArcticAurora,
        WinterTheme::MoonlitSilver,
        WinterTheme::CozyHearth,
        WinterTheme::HolidaySparkle,
    ];

    /// Stable machine identifier used in JSON persistence and CLI arguments.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ClassicFrost => "classic_frost",
            Self::ArcticAurora => "arctic_aurora",
            Self::MoonlitSilver => "moonlit_silver",
            Self::CozyHearth => "cozy_hearth",
            Self::HolidaySparkle => "holiday_sparkle",
        }
    }

    /// Human-readable English label for UI controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ClassicFrost => "Classic Frost",
            Self::ArcticAurora => "Arctic Aurora",
            Self::MoonlitSilver => "Moonlit Silver",
            Self::CozyHearth => "Cozy Hearth",
            Self::HolidaySparkle => "Holiday Sparkle",
        }
    }

    /// Parses a theme identifier, returning `None` for unknown values.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "classic_frost" => Some(Self::ClassicFrost),
            "arctic_aurora" => Some(Self::ArcticAurora),
            "moonlit_silver" => Some(Self::MoonlitSilver),
            "cozy_hearth" => Some(Self::CozyHearth),
            "holiday_sparkle" => Some(Self::HolidaySparkle),
            _ => None,
        }
    }
}

/// Canonical public release page opened manually when the user clicks "Check for Updates...".
pub const RELEASES_LATEST_URL: &str =
    "https://github.com/briannguyen9489032-beep/window-frost/releases/latest";

/// Default normalized flake size multiplier.
pub const DEFAULT_FLAKE_SIZE: f32 = 1.20;
/// Default normalized drift thickness multiplier.
pub const DEFAULT_SNOW_DEPTH: f32 = 1.35;
/// Default normalized ambient melt speed.
pub const DEFAULT_MELT_SPEED: f32 = 0.12;
/// Default frosted screen-corner vignette intensity.
pub const DEFAULT_FROST_VIGNETTE: f32 = 0.30;

/// User-facing Window Frost configuration persisted across sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppConfig {
    pub schema_version: u32,
    pub preset: WeatherPreset,
    pub theme: WinterTheme,
    pub intensity: f32,
    pub wind: f32,
    pub wind_mode: WindMode,
    pub flake_size: f32,
    pub snow_depth: f32,
    pub melt_speed: f32,
    pub frost_vignette: f32,
    pub accumulation_enabled: bool,
    pub icicles_enabled: bool,
    pub cursor_brush_enabled: bool,
    pub taskbar_snow_enabled: bool,
    pub desktop_icons_enabled: bool,
    pub snowman_enabled: bool,
    pub snowplow_enabled: bool,
    pub toys_enabled: bool,
    pub startup_enabled: bool,
    pub auto_update_check_enabled: bool,
    pub battery_mode: BatteryMode,
}

impl Default for AppConfig {
    fn default() -> Self {
        let preset = WeatherPreset::default();
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            preset,
            theme: WinterTheme::default(),
            intensity: preset.default_intensity(),
            wind: preset.default_wind(),
            wind_mode: preset.default_wind_mode(),
            flake_size: DEFAULT_FLAKE_SIZE,
            snow_depth: DEFAULT_SNOW_DEPTH,
            melt_speed: DEFAULT_MELT_SPEED,
            frost_vignette: DEFAULT_FROST_VIGNETTE,
            accumulation_enabled: true,
            icicles_enabled: true,
            cursor_brush_enabled: true,
            taskbar_snow_enabled: true,
            desktop_icons_enabled: true,
            snowman_enabled: true,
            snowplow_enabled: true,
            toys_enabled: true,
            startup_enabled: false,
            auto_update_check_enabled: true,
            battery_mode: BatteryMode::default(),
        }
    }
}

impl AppConfig {
    /// Returns `true` when `intensity`, `wind`, and `wind_mode` match the active [`WeatherPreset`] defaults.
    pub fn matches_active_preset(&self) -> bool {
        (self.intensity - self.preset.default_intensity()).abs() <= 0.005
            && (self.wind - self.preset.default_wind()).abs() <= 0.005
            && self.wind_mode == self.preset.default_wind_mode()
    }

    /// Clamps numeric fields to valid ranges and replaces non-finite floats with defaults.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = CONFIG_SCHEMA_VERSION;
        self.intensity = if self.intensity.is_finite() {
            self.intensity.clamp(0.0, 1.0)
        } else {
            self.preset.default_intensity()
        };
        self.wind = if self.wind.is_finite() {
            self.wind.clamp(-1.0, 1.0)
        } else {
            self.preset.default_wind()
        };
        self.flake_size = if self.flake_size.is_finite() {
            self.flake_size.clamp(0.5, 2.0)
        } else {
            DEFAULT_FLAKE_SIZE
        };
        self.snow_depth = if self.snow_depth.is_finite() {
            self.snow_depth.clamp(0.3, 2.0)
        } else {
            DEFAULT_SNOW_DEPTH
        };
        self.melt_speed = if self.melt_speed.is_finite() {
            self.melt_speed.clamp(0.0, 2.0)
        } else {
            DEFAULT_MELT_SPEED
        };
        self.frost_vignette = if self.frost_vignette.is_finite() {
            self.frost_vignette.clamp(0.0, 1.0)
        } else {
            DEFAULT_FROST_VIGNETTE
        };
        self
    }

    /// Serializes the configuration into deterministic formatted JSON.
    pub fn to_json(&self) -> String {
        let cfg = self.sanitized();
        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": {},\n",
                "  \"preset\": \"{}\",\n",
                "  \"theme\": \"{}\",\n",
                "  \"intensity\": {:.4},\n",
                "  \"wind\": {:.4},\n",
                "  \"wind_mode\": \"{}\",\n",
                "  \"flake_size\": {:.4},\n",
                "  \"snow_depth\": {:.4},\n",
                "  \"melt_speed\": {:.4},\n",
                "  \"frost_vignette\": {:.4},\n",
                "  \"accumulation_enabled\": {},\n",
                "  \"icicles_enabled\": {},\n",
                "  \"cursor_brush_enabled\": {},\n",
                "  \"taskbar_snow_enabled\": {},\n",
                "  \"desktop_icons_enabled\": {},\n",
                "  \"snowman_enabled\": {},\n",
                "  \"snowplow_enabled\": {},\n",
                "  \"toys_enabled\": {},\n",
                "  \"startup_enabled\": {},\n",
                "  \"auto_update_check_enabled\": {},\n",
                "  \"battery_mode\": \"{}\"\n",
                "}}\n"
            ),
            cfg.schema_version,
            cfg.preset.id(),
            cfg.theme.id(),
            cfg.intensity,
            cfg.wind,
            cfg.wind_mode.id(),
            cfg.flake_size,
            cfg.snow_depth,
            cfg.melt_speed,
            cfg.frost_vignette,
            cfg.accumulation_enabled,
            cfg.icicles_enabled,
            cfg.cursor_brush_enabled,
            cfg.taskbar_snow_enabled,
            cfg.desktop_icons_enabled,
            cfg.snowman_enabled,
            cfg.snowplow_enabled,
            cfg.toys_enabled,
            cfg.startup_enabled,
            cfg.auto_update_check_enabled,
            cfg.battery_mode.id(),
        )
    }

    /// Parses a JSON configuration object, falling back to `Default` if malformed or unsupported.
    pub fn from_json(input: &str) -> Self {
        let Some(entries) = parse_flat_json_object(input) else {
            return Self::default();
        };

        let mut cfg = Self::default();
        let mut saw_version = false;
        let mut saw_wind_mode = false;
        let mut saw_snowman = false;
        let mut saw_snowplow = false;

        for (key, val) in entries {
            match (key.as_ref(), val) {
                ("schema_version", JsonVal::Num(n)) => {
                    if !n.is_finite()
                        || n < 0.0
                        || (n.fract() != 0.0)
                        || (n as u32) != CONFIG_SCHEMA_VERSION
                    {
                        return Self::default();
                    }
                    saw_version = true;
                }
                ("preset", JsonVal::Str(s)) => {
                    if let Some(p) = WeatherPreset::from_id(s.as_ref()) {
                        cfg.preset = p;
                        if !saw_wind_mode {
                            cfg.wind_mode = p.default_wind_mode();
                        }
                    }
                }
                ("theme", JsonVal::Str(s)) => {
                    if let Some(t) = WinterTheme::from_id(s.as_ref()) {
                        cfg.theme = t;
                    }
                }
                ("intensity", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.intensity = n;
                    }
                }
                ("wind", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.wind = n;
                    }
                }
                ("wind_mode", JsonVal::Str(s)) => {
                    if let Some(m) = WindMode::from_id(s.as_ref()) {
                        cfg.wind_mode = m;
                        saw_wind_mode = true;
                    }
                }
                ("flake_size", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.flake_size = n;
                    }
                }
                ("snow_depth", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.snow_depth = n;
                    }
                }
                ("melt_speed", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.melt_speed = n;
                    }
                }
                ("frost_vignette", JsonVal::Num(n)) => {
                    if n.is_finite() {
                        cfg.frost_vignette = n;
                    }
                }
                ("accumulation_enabled", JsonVal::Bool(b)) => cfg.accumulation_enabled = b,
                ("icicles_enabled", JsonVal::Bool(b)) => cfg.icicles_enabled = b,
                ("cursor_brush_enabled", JsonVal::Bool(b)) => cfg.cursor_brush_enabled = b,
                ("taskbar_snow_enabled", JsonVal::Bool(b)) => cfg.taskbar_snow_enabled = b,
                ("desktop_icons_enabled", JsonVal::Bool(b)) => cfg.desktop_icons_enabled = b,
                ("snowman_enabled", JsonVal::Bool(b)) => {
                    cfg.snowman_enabled = b;
                    saw_snowman = true;
                }
                ("snowplow_enabled", JsonVal::Bool(b)) => {
                    cfg.snowplow_enabled = b;
                    saw_snowplow = true;
                }
                ("toys_enabled", JsonVal::Bool(b)) => {
                    cfg.toys_enabled = b;
                    if !saw_snowman {
                        cfg.snowman_enabled = b;
                    }
                    if !saw_snowplow {
                        cfg.snowplow_enabled = b;
                    }
                }
                ("startup_enabled", JsonVal::Bool(b)) => cfg.startup_enabled = b,
                ("auto_update_check_enabled", JsonVal::Bool(b)) => {
                    cfg.auto_update_check_enabled = b;
                }
                ("battery_mode", JsonVal::Str(s)) => {
                    if let Some(m) = BatteryMode::from_id(s.as_ref()) {
                        cfg.battery_mode = m;
                    }
                }
                _ => {}
            }
        }

        if !saw_version {
            return Self::default();
        }
        if saw_snowman || saw_snowplow {
            cfg.toys_enabled = cfg.snowman_enabled || cfg.snowplow_enabled;
        }
        cfg.sanitized()
    }
}

enum JsonVal<'a> {
    Str(Cow<'a, str>),
    Num(f32),
    Bool(bool),
}

fn parse_flat_json_object(input: &str) -> Option<Vec<(Cow<'_, str>, JsonVal<'_>)>> {
    let bytes = input.as_bytes();
    let mut idx = skip_ws(bytes, 0);
    if bytes.get(idx).copied() != Some(b'{') {
        return None;
    }
    idx = skip_ws(bytes, idx + 1);
    let mut out = Vec::new();
    if bytes.get(idx).copied() == Some(b'}') {
        idx = skip_ws(bytes, idx + 1);
        return if idx == bytes.len() { Some(out) } else { None };
    }

    loop {
        let (key, next_idx) = parse_json_str(input, idx)?;
        idx = skip_ws(bytes, next_idx);
        if bytes.get(idx).copied() != Some(b':') {
            return None;
        }
        idx = skip_ws(bytes, idx + 1);

        let (val, after_val) = match bytes.get(idx).copied()? {
            b'"' => {
                let (s, next) = parse_json_str(input, idx)?;
                (JsonVal::Str(s), next)
            }
            b't' if input[idx..].starts_with("true") => (JsonVal::Bool(true), idx + 4),
            b'f' if input[idx..].starts_with("false") => (JsonVal::Bool(false), idx + 5),
            _ => {
                let start = idx;
                while idx < bytes.len()
                    && (bytes[idx].is_ascii_digit()
                        || matches!(bytes[idx], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    idx += 1;
                }
                if idx == start {
                    return None;
                }
                let num: f32 = input[start..idx].parse().ok()?;
                (JsonVal::Num(num), idx)
            }
        };

        out.push((key, val));
        idx = skip_ws(bytes, after_val);
        match bytes.get(idx).copied() {
            Some(b',') => idx = skip_ws(bytes, idx + 1),
            Some(b'}') => {
                idx = skip_ws(bytes, idx + 1);
                return if idx == bytes.len() { Some(out) } else { None };
            }
            _ => return None,
        }
    }
}

fn skip_ws(bytes: &[u8], mut idx: usize) -> usize {
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    idx
}

fn parse_hex_u16(hex: &[u8]) -> Option<u16> {
    if hex.len() != 4 {
        return None;
    }
    let mut val = 0u16;
    for &b in hex {
        let digit = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => return None,
        };
        val = (val << 4) | u16::from(digit);
    }
    Some(val)
}

fn parse_json_str(input: &str, idx: usize) -> Option<(Cow<'_, str>, usize)> {
    let bytes = input.as_bytes();
    if bytes.get(idx).copied() != Some(b'"') {
        return None;
    }
    let start = idx + 1;
    let mut cur = start;
    while cur < bytes.len() {
        let b = bytes[cur];
        if b == b'"' {
            return Some((Cow::Borrowed(&input[start..cur]), cur + 1));
        }
        if b < 0x20 {
            return None;
        }
        if b == b'\\' {
            break;
        }
        cur += 1;
    }

    if cur >= bytes.len() {
        return None;
    }

    let mut out = String::from(&input[start..cur]);
    loop {
        if cur >= bytes.len() {
            return None;
        }
        let b = bytes[cur];
        if b == b'"' {
            return Some((Cow::Owned(out), cur + 1));
        }
        if b < 0x20 {
            return None;
        }
        if b == b'\\' {
            cur += 1;
            let esc = *bytes.get(cur)?;
            cur += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{0008}'),
                b'f' => out.push('\u{000C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let hex_end = cur.checked_add(4)?;
                    let code = parse_hex_u16(bytes.get(cur..hex_end)?)?;
                    cur = hex_end;
                    if (0xD800..=0xDBFF).contains(&code) {
                        let esc_end = cur.checked_add(2)?;
                        if bytes.get(cur..esc_end) != Some(b"\\u") {
                            return None;
                        }
                        cur = esc_end;
                        let low_end = cur.checked_add(4)?;
                        let low = parse_hex_u16(bytes.get(cur..low_end)?)?;
                        cur = low_end;
                        if !(0xDC00..=0xDFFF).contains(&low) {
                            return None;
                        }
                        let cp = 0x10000
                            + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                        out.push(char::from_u32(cp)?);
                    } else if (0xDC00..=0xDFFF).contains(&code) {
                        return None;
                    } else {
                        out.push(char::from_u32(u32::from(code))?);
                    }
                }
                _ => return None,
            }
        } else {
            let chunk_start = cur;
            cur += 1;
            while cur < bytes.len()
                && bytes[cur] != b'\\'
                && bytes[cur] != b'"'
                && bytes[cur] >= 0x20
            {
                cur += 1;
            }
            out.push_str(&input[chunk_start..cur]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppConfig, BatteryMode, CONFIG_SCHEMA_VERSION, WeatherPreset};

    #[test]
    fn sanitize_clamps_and_rejects_non_finite_floats() {
        let dirty = AppConfig {
            schema_version: 99,
            preset: WeatherPreset::WinterStorm,
            intensity: f32::NAN,
            wind: -5.0,
            ..AppConfig::default()
        }
        .sanitized();

        assert_eq!(dirty.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(
            dirty.intensity,
            WeatherPreset::WinterStorm.default_intensity()
        );
        assert_eq!(dirty.wind, -1.0);

        let high = AppConfig {
            intensity: 4.5,
            wind: f32::INFINITY,
            ..AppConfig::default()
        }
        .sanitized();
        assert_eq!(high.intensity, 1.0);
        assert_eq!(high.wind, WeatherPreset::GentleSnow.default_wind());
    }

    #[test]
    fn json_round_trip_and_invalid_fallbacks() {
        use super::{
            DEFAULT_FLAKE_SIZE, DEFAULT_FROST_VIGNETTE, DEFAULT_MELT_SPEED, DEFAULT_SNOW_DEPTH,
            WindMode, WinterTheme,
        };

        let cfg = AppConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            preset: WeatherPreset::Blizzard,
            theme: WinterTheme::ArcticAurora,
            intensity: 0.92,
            wind: -0.35,
            wind_mode: WindMode::Swirling,
            flake_size: 1.65,
            snow_depth: 1.80,
            melt_speed: 0.75,
            frost_vignette: 0.55,
            accumulation_enabled: false,
            icicles_enabled: true,
            cursor_brush_enabled: false,
            taskbar_snow_enabled: true,
            desktop_icons_enabled: false,
            snowman_enabled: true,
            snowplow_enabled: false,
            toys_enabled: true,
            startup_enabled: true,
            auto_update_check_enabled: false,
            battery_mode: BatteryMode::PauseOnBattery,
        };
        let encoded = cfg.to_json();
        let decoded = AppConfig::from_json(&encoded);
        assert_eq!(decoded.preset, cfg.preset);
        assert_eq!(decoded.theme, cfg.theme);
        assert!((decoded.intensity - cfg.intensity).abs() < 0.001);
        assert!((decoded.wind - cfg.wind).abs() < 0.001);
        assert_eq!(decoded.wind_mode, cfg.wind_mode);
        assert!((decoded.flake_size - cfg.flake_size).abs() < 0.001);
        assert!((decoded.snow_depth - cfg.snow_depth).abs() < 0.001);
        assert!((decoded.melt_speed - cfg.melt_speed).abs() < 0.001);
        assert!((decoded.frost_vignette - cfg.frost_vignette).abs() < 0.001);
        assert_eq!(decoded.accumulation_enabled, cfg.accumulation_enabled);
        assert_eq!(decoded.icicles_enabled, cfg.icicles_enabled);
        assert_eq!(decoded.cursor_brush_enabled, cfg.cursor_brush_enabled);
        assert_eq!(decoded.taskbar_snow_enabled, cfg.taskbar_snow_enabled);
        assert_eq!(decoded.desktop_icons_enabled, cfg.desktop_icons_enabled);
        assert_eq!(decoded.snowman_enabled, cfg.snowman_enabled);
        assert_eq!(decoded.snowplow_enabled, cfg.snowplow_enabled);
        assert_eq!(decoded.toys_enabled, cfg.toys_enabled);
        assert_eq!(decoded.startup_enabled, cfg.startup_enabled);
        assert_eq!(
            decoded.auto_update_check_enabled,
            cfg.auto_update_check_enabled
        );
        assert_eq!(decoded.battery_mode, cfg.battery_mode);

        // Legacy configs with only `toys_enabled` propagate cleanly to individual toys.
        let legacy_toys = AppConfig::from_json(r#"{"schema_version": 1, "toys_enabled": false}"#);
        assert!(!legacy_toys.toys_enabled);
        assert!(!legacy_toys.snowman_enabled);
        assert!(!legacy_toys.snowplow_enabled);
        assert!(legacy_toys.desktop_icons_enabled);

        // Existing v0.2.0 config files without visual tuning fields load cleanly with defaults.
        let v02_json = r#"{"schema_version": 1, "preset": "winter_storm", "intensity": 0.78}"#;
        let compat = AppConfig::from_json(v02_json);
        assert_eq!(compat.preset, WeatherPreset::WinterStorm);
        assert_eq!(compat.theme, WinterTheme::ClassicFrost);
        assert!((compat.flake_size - DEFAULT_FLAKE_SIZE).abs() < f32::EPSILON);
        assert!((compat.snow_depth - DEFAULT_SNOW_DEPTH).abs() < f32::EPSILON);
        assert!((compat.melt_speed - DEFAULT_MELT_SPEED).abs() < f32::EPSILON);
        assert!((compat.frost_vignette - DEFAULT_FROST_VIGNETTE).abs() < f32::EPSILON);

        assert_eq!(AppConfig::from_json("not valid json"), AppConfig::default());
        assert_eq!(
            AppConfig::from_json(r#"{"schema_version": 999, "preset": "blizzard"}"#),
            AppConfig::default()
        );
        assert_eq!(
            AppConfig::from_json(r#"{"preset": "blizzard"}"#),
            AppConfig::default()
        );
    }

    #[test]
    fn json_escapes_preserve_known_fields_and_reject_malformed_escapes() {
        let with_escapes = concat!(
            "{\n",
            "  \"schema_version\": 1,\n",
            "  \"note\": \"a\\\\b \\\"quoted\\\" \\/ \\b\\f\\n\\r\\t \\u0041 \\uD83D\\uDE00\",\n",
            "  \"\\u0070reset\": \"winter_storm\",\n",
            "  \"intensity\": 0.85,\n",
            "  \"toys_enabled\": false,\n",
            "  \"battery_mode\": \"full\"\n",
            "}"
        );
        let parsed = AppConfig::from_json(with_escapes);
        assert_eq!(parsed.preset, WeatherPreset::WinterStorm);
        assert!((parsed.intensity - 0.85).abs() < 0.001);
        assert!(!parsed.toys_enabled);
        assert_eq!(parsed.battery_mode, BatteryMode::Full);

        let (borrowed, _) = super::parse_json_str(r#""plain""#, 0).expect("valid plain string");
        assert!(matches!(borrowed, std::borrow::Cow::Borrowed("plain")));

        let (owned, _) =
            super::parse_json_str(r#""a\\b \"quoted\" \u0041 \uD83D\uDE00""#, 0).expect("escaped");
        assert!(matches!(owned, std::borrow::Cow::Owned(_)));
        assert_eq!(owned.as_ref(), "a\\b \"quoted\" A 😀");

        let malformed_inputs = [
            r#"{"schema_version": 1, "preset": "blizzard", "note": "dangling\"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "bad \x escape"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "short \u12"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "nonhex \u12ZZ"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "lone high \uD83D"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "bad pair \uD83D\u0041"}"#,
            r#"{"schema_version": 1, "preset": "blizzard", "note": "lone low \uDE00"}"#,
        ];
        for bad in malformed_inputs {
            assert_eq!(
                AppConfig::from_json(bad),
                AppConfig::default(),
                "malformed JSON must fall back to defaults: {bad}"
            );
        }
    }

    #[test]
    fn matches_active_preset_detects_custom_weather_overrides_only() {
        use crate::{Command, WindMode, WinterTheme};

        let mut cfg = AppConfig::default();
        assert!(cfg.matches_active_preset());

        // Non-weather visual/theme tweaks must NOT mark the weather preset as custom.
        cfg.flake_size = 1.75;
        cfg.theme = WinterTheme::ArcticAurora;
        assert!(cfg.matches_active_preset());

        // Overriding intensity, wind, or wind_mode marks the preset as custom until SetPreset resets it.
        cfg.intensity = 0.90;
        assert!(!cfg.matches_active_preset());

        cfg.intensity = cfg.preset.default_intensity();
        cfg.wind = -0.60;
        assert!(!cfg.matches_active_preset());

        cfg.wind = cfg.preset.default_wind();
        cfg.wind_mode = WindMode::Swirling;
        assert!(!cfg.matches_active_preset());

        let _ = cfg.apply_command(Command::SetPreset(WeatherPreset::WinterStorm));
        assert!(cfg.matches_active_preset());
    }
}
