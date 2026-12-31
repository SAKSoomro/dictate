use rune::{DoublePress, ShortcutModifier};
#[cfg(test)]
use rune::Shortcut;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const AUTO_LANGUAGE: &str = "auto";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoublePressKey {
    RightAlt,
    Alt,
    RightCtrl,
    Ctrl,
    RightShift,
    Shift,
}

impl DoublePressKey {
    pub fn to_modifier(self) -> ShortcutModifier {
        match self {
            Self::RightAlt => ShortcutModifier::RightAlt,
            Self::Alt => ShortcutModifier::Alt,
            Self::RightCtrl => ShortcutModifier::RightCtrl,
            Self::Ctrl => ShortcutModifier::Ctrl,
            Self::RightShift => ShortcutModifier::RightShift,
            Self::Shift => ShortcutModifier::Shift,
        }
    }

    pub fn keycap(self) -> &'static str {
        match self {
            Self::RightAlt => "Right Alt",
            Self::Alt => "Alt",
            Self::RightCtrl => "Right Ctrl",
            Self::Ctrl => "Ctrl",
            Self::RightShift => "Right Shift",
            Self::Shift => "Shift",
        }
    }

    pub fn to_double_press(self) -> DoublePress {
        DoublePress::new(self.to_modifier())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub enum TriggerConfig {
    Chord(String),
    DoublePress(DoublePressKey),
}

impl TriggerConfig {
    #[cfg(test)]
    pub fn parse_chord(&self) -> Option<Shortcut> {
        match self {
            Self::Chord(s) => s.parse::<Shortcut>().ok(),
            Self::DoublePress(_) => None,
        }
    }

    pub fn keycaps(&self) -> Vec<String> {
        match self {
            Self::Chord(s) => format_chord_keycaps(s),
            Self::DoublePress(k) => vec!["2×".into(), k.keycap().into()],
        }
    }

    pub fn display_label(&self) -> String {
        match self {
            Self::Chord(_) => self.keycaps().join(" + "),
            Self::DoublePress(k) => format!("Double-tap {}", k.keycap()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerPreset {
    pub label: &'static str,
    pub trigger: TriggerConfig,
}

pub fn trigger_presets() -> Vec<TriggerPreset> {
    vec![
        TriggerPreset {
            label: "Ctrl + Shift + Space",
            trigger: TriggerConfig::Chord("ctrl+shift+space".into()),
        },
        TriggerPreset {
            label: "Alt + Space",
            trigger: TriggerConfig::Chord("alt+space".into()),
        },
        TriggerPreset {
            label: "F8",
            trigger: TriggerConfig::Chord("f8".into()),
        },
        TriggerPreset {
            label: "2× Right Alt",
            trigger: TriggerConfig::DoublePress(DoublePressKey::RightAlt),
        },
    ]
}

fn default_language() -> String {
    AUTO_LANGUAGE.into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig {
    pub trigger: TriggerConfig,
    /// `"auto"` for TinyLID 75-language auto-detect, or any ISO language code from `models::LANGUAGES`.
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            trigger: TriggerConfig::Chord("ctrl+shift+space".into()),
            language: AUTO_LANGUAGE.into(),
        }
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_file_path();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create config dir: {e}"))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize config: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("write config: {e}"))?;
        fs::rename(&tmp, &path)
            .or_else(|_| {
                let _ = fs::remove_file(&path);
                fs::rename(&tmp, &path)
            })
            .map_err(|e| format!("commit config: {e}"))?;
        Ok(())
    }
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("Dictate");
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".dictate");
        }
    }
    PathBuf::from(".dictate")
}

pub fn models_dir() -> PathBuf {
    app_data_dir().join("models")
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn format_chord_keycaps(chord: &str) -> Vec<String> {
    chord
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".into(),
            "alt" | "opt" | "option" => "Alt".into(),
            "shift" => "Shift".into(),
            "super" | "win" | "meta" | "cmd" | "command" | "logo" => "Win".into(),
            "space" | "spacebar" => "Space".into(),
            "enter" | "return" => "Enter".into(),
            "escape" | "esc" => "Esc".into(),
            "backspace" => "Backspace".into(),
            "delete" | "del" => "Del".into(),
            "tab" => "Tab".into(),
            "insert" => "Ins".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" => "PgUp".into(),
            "pagedown" => "PgDn".into(),
            "printscreen" | "print" | "prtsc" => "PrtSc".into(),
            "left" => "←".into(),
            "right" => "→".into(),
            "up" => "↑".into(),
            "down" => "↓".into(),
            "minus" => "-".into(),
            "equal" | "plus" => "=".into(),
            "comma" => ",".into(),
            "period" => ".".into(),
            "slash" => "/".into(),
            "semicolon" => ";".into(),
            "quote" => "'".into(),
            "bracketleft" => "[".into(),
            "bracketright" => "]".into(),
            "backslash" => "\\".into(),
            "backquote" => "`".into(),
            f if f.starts_with('f')
                && f[1..].chars().all(|c| c.is_ascii_digit())
                && !f[1..].is_empty() =>
            {
                f.to_ascii_uppercase()
            }
            other => other.to_ascii_uppercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_and_presets_are_valid() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.language, AUTO_LANGUAGE);
        assert!(cfg.trigger.parse_chord().is_some());
        assert_eq!(cfg.trigger.keycaps(), vec!["Ctrl", "Shift", "Space"]);

        for preset in trigger_presets() {
            match &preset.trigger {
                TriggerConfig::Chord(_) => assert!(preset.trigger.parse_chord().is_some()),
                TriggerConfig::DoublePress(k) => {
                    let _ = k.to_double_press();
                }
            }
        }
    }

    #[test]
    fn config_round_trips_through_json() {
        let cfg = AppConfig {
            trigger: TriggerConfig::DoublePress(DoublePressKey::RightAlt),
            language: "ur".into(),
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.trigger, cfg.trigger);
        assert_eq!(back.language, "ur");
    }
}
