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

/// User-facing Window Frost configuration persisted across sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppConfig {
    pub schema_version: u32,
    pub preset: WeatherPreset,
    pub intensity: f32,
    pub wind: f32,
    pub accumulation_enabled: bool,
    pub icicles_enabled: bool,
    pub cursor_brush_enabled: bool,
    pub taskbar_snow_enabled: bool,
    pub toys_enabled: bool,
    pub startup_enabled: bool,
    pub battery_mode: BatteryMode,
}

impl Default for AppConfig {
    fn default() -> Self {
        let preset = WeatherPreset::default();
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            preset,
            intensity: preset.default_intensity(),
            wind: preset.default_wind(),
            accumulation_enabled: true,
            icicles_enabled: true,
            cursor_brush_enabled: true,
            taskbar_snow_enabled: true,
            toys_enabled: true,
            startup_enabled: false,
            battery_mode: BatteryMode::default(),
        }
    }
}

impl AppConfig {
    /// Clamps numeric fields to valid ranges and replaces non-finite floats with preset defaults.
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
                "  \"intensity\": {:.4},\n",
                "  \"wind\": {:.4},\n",
                "  \"accumulation_enabled\": {},\n",
                "  \"icicles_enabled\": {},\n",
                "  \"cursor_brush_enabled\": {},\n",
                "  \"taskbar_snow_enabled\": {},\n",
                "  \"toys_enabled\": {},\n",
                "  \"startup_enabled\": {},\n",
                "  \"battery_mode\": \"{}\"\n",
                "}}\n"
            ),
            cfg.schema_version,
            cfg.preset.id(),
            cfg.intensity,
            cfg.wind,
            cfg.accumulation_enabled,
            cfg.icicles_enabled,
            cfg.cursor_brush_enabled,
            cfg.taskbar_snow_enabled,
            cfg.toys_enabled,
            cfg.startup_enabled,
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
                ("accumulation_enabled", JsonVal::Bool(b)) => cfg.accumulation_enabled = b,
                ("icicles_enabled", JsonVal::Bool(b)) => cfg.icicles_enabled = b,
                ("cursor_brush_enabled", JsonVal::Bool(b)) => cfg.cursor_brush_enabled = b,
                ("taskbar_snow_enabled", JsonVal::Bool(b)) => cfg.taskbar_snow_enabled = b,
                ("toys_enabled", JsonVal::Bool(b)) => cfg.toys_enabled = b,
                ("startup_enabled", JsonVal::Bool(b)) => cfg.startup_enabled = b,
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
        let cfg = AppConfig {
            schema_version: CONFIG_SCHEMA_VERSION,
            preset: WeatherPreset::Blizzard,
            intensity: 0.92,
            wind: -0.35,
            accumulation_enabled: false,
            icicles_enabled: true,
            cursor_brush_enabled: false,
            taskbar_snow_enabled: true,
            toys_enabled: false,
            startup_enabled: true,
            battery_mode: BatteryMode::PauseOnBattery,
        };
        let encoded = cfg.to_json();
        let decoded = AppConfig::from_json(&encoded);
        assert_eq!(decoded.preset, cfg.preset);
        assert!((decoded.intensity - cfg.intensity).abs() < 0.001);
        assert!((decoded.wind - cfg.wind).abs() < 0.001);
        assert_eq!(decoded.accumulation_enabled, cfg.accumulation_enabled);
        assert_eq!(decoded.icicles_enabled, cfg.icicles_enabled);
        assert_eq!(decoded.cursor_brush_enabled, cfg.cursor_brush_enabled);
        assert_eq!(decoded.taskbar_snow_enabled, cfg.taskbar_snow_enabled);
        assert_eq!(decoded.toys_enabled, cfg.toys_enabled);
        assert_eq!(decoded.startup_enabled, cfg.startup_enabled);
        assert_eq!(decoded.battery_mode, cfg.battery_mode);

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
}
