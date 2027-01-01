//! User settings. The file is `%APPDATA%\win-battery-overlay\config.toml`.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub hotkey: String,
    pub corner: Corner,
    /// 0 keeps the overlay open until the next toggle.
    pub hide_after_secs: u32,
    pub poll_secs: u32,
    pub low_percent: u8,
    pub critical_percent: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Ctrl+Alt+B".into(),
            corner: Corner::TopRight,
            hide_after_secs: 6,
            poll_secs: 300,
            low_percent: 20,
            critical_percent: 5,
        }
    }
}

const POLL_RANGE: std::ops::RangeInclusive<u32> = 60..=3600;
const PERCENT_RANGE: std::ops::RangeInclusive<u8> = 1..=99;
const HIDE_MAX_SECS: u32 = 3600;

impl Corner {
    fn parse(text: &str) -> Option<Self> {
        let key: String = text
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_ascii_lowercase();
        match key.as_str() {
            "topleft" => Some(Self::TopLeft),
            "topright" => Some(Self::TopRight),
            "bottomleft" => Some(Self::BottomLeft),
            "bottomright" => Some(Self::BottomRight),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }
}

/// Full path of the config file. `None` when APPDATA is not set.
pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("win-battery-overlay").join("config.toml"))
}

/// Reads `key = value` lines. Quotes and `#` comments are allowed.
fn parse_pairs(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.starts_with('#') || key.starts_with('[') {
            continue;
        }
        pairs.push((key.to_ascii_lowercase(), parse_value(rest)));
    }
    pairs
}

fn parse_value(raw: &str) -> String {
    let raw = raw.trim();
    let mut chars = raw.chars();
    match chars.next() {
        Some(quote @ ('"' | '\'')) => {
            let mut out = String::new();
            let mut escaped = false;
            for c in chars {
                if escaped {
                    out.push(c);
                    escaped = false;
                } else if c == '\\' && quote == '"' {
                    escaped = true;
                } else if c == quote {
                    break;
                } else {
                    out.push(c);
                }
            }
            out
        }
        _ => raw.split('#').next().unwrap_or("").trim().to_string(),
    }
}

impl Config {
    /// Reads the file. A first start writes the defaults.
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(error) => {
                if error.kind() == std::io::ErrorKind::NotFound {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(&path, Self::default().template());
                }
                Self::default()
            }
        }
    }

    /// Bad or missing values keep their default.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for (key, value) in parse_pairs(text) {
            match key.as_str() {
                "hotkey" if !value.is_empty() => config.hotkey = value,
                "corner" => {
                    if let Some(corner) = Corner::parse(&value) {
                        config.corner = corner;
                    }
                }
                "hide_after_secs" => {
                    if let Some(n) = value.parse::<u32>().ok().filter(|n| *n <= HIDE_MAX_SECS) {
                        config.hide_after_secs = n;
                    }
                }
                "poll_secs" => {
                    if let Some(n) = value.parse().ok().filter(|n| POLL_RANGE.contains(n)) {
                        config.poll_secs = n;
                    }
                }
                "low_percent" => {
                    if let Some(n) = value.parse().ok().filter(|n| PERCENT_RANGE.contains(n)) {
                        config.low_percent = n;
                    }
                }
                "critical_percent" => {
                    if let Some(n) = value.parse().ok().filter(|n| PERCENT_RANGE.contains(n)) {
                        config.critical_percent = n;
                    }
                }
                _ => {}
            }
        }
        if config.critical_percent >= config.low_percent {
            let default = Self::default();
            config.low_percent = default.low_percent;
            config.critical_percent = default.critical_percent;
        }
        config
    }

    fn template(&self) -> String {
        format!(
            "# Win Battery Overlay. Restart the app after you edit this file.\n\
             \n\
             # Key to show the overlay. Example: Ctrl+Alt+B\n\
             hotkey = \"{}\"\n\
             \n\
             # top-left, top-right, bottom-left or bottom-right\n\
             corner = \"{}\"\n\
             \n\
             # Seconds before the overlay hides. 0 keeps it open.\n\
             hide_after_secs = {}\n\
             \n\
             # Seconds between two battery checks (60 to 3600).\n\
             poll_secs = {}\n\
             \n\
             # Alert levels in percent (1 to 99). Critical must be below low.\n\
             low_percent = {}\n\
             critical_percent = {}\n",
            self.hotkey,
            self.corner.name(),
            self.hide_after_secs,
            self.poll_secs,
            self.low_percent,
            self.critical_percent,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_gives_defaults() {
        assert_eq!(Config::parse(""), Config::default());
    }

    #[test]
    fn template_round_trips() {
        let config = Config {
            hotkey: "Ctrl+Shift+F9".into(),
            corner: Corner::BottomLeft,
            hide_after_secs: 0,
            poll_secs: 120,
            low_percent: 30,
            critical_percent: 10,
        };
        assert_eq!(Config::parse(&config.template()), config);
        assert_eq!(Config::parse(&Config::default().template()), Config::default());
    }

    #[test]
    fn reads_quotes_and_comments() {
        let text =
            "# note\n hotkey = 'Alt+F1' # tail\ncorner=\"Bottom-Right\"\npoll_secs = 90 # x\n";
        let config = Config::parse(text);
        assert_eq!(config.hotkey, "Alt+F1");
        assert_eq!(config.corner, Corner::BottomRight);
        assert_eq!(config.poll_secs, 90);
    }

    #[test]
    fn hash_inside_quotes_stays() {
        assert_eq!(parse_value(r#""a#b" # c"#), "a#b");
    }

    #[test]
    fn bad_values_fall_back() {
        let text =
            "corner = middle\npoll_secs = 5\nlow_percent = abc\nhide_after_secs = -1\nhotkey =\n";
        assert_eq!(Config::parse(text), Config::default());
    }

    #[test]
    fn limits_are_checked() {
        assert_eq!(Config::parse("poll_secs = 3601").poll_secs, 300);
        assert_eq!(Config::parse("poll_secs = 3600").poll_secs, 3600);
        assert_eq!(Config::parse("low_percent = 100").low_percent, 20);
        assert_eq!(Config::parse("critical_percent = 0").critical_percent, 5);
        assert_eq!(Config::parse("hide_after_secs = 0").hide_after_secs, 0);
    }

    #[test]
    fn critical_must_be_below_low() {
        let config = Config::parse("low_percent = 10\ncritical_percent = 10");
        assert_eq!((config.low_percent, config.critical_percent), (20, 5));
        let config = Config::parse("low_percent = 40\ncritical_percent = 15");
        assert_eq!((config.low_percent, config.critical_percent), (40, 15));
    }

    #[test]
    fn junk_lines_do_not_panic() {
        let _ = Config::parse("=\n===\n[section]\nkey\n\"\n = = =\n\u{1F600} = \u{1F600}");
    }
}
