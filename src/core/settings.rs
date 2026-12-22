//! INI settings serializer/parser with safe clamping, MRU recent files,
//! ThemeMode (System/Light/Dark/Paper), AccentMode (System/Preset), and ReaderMode (Reader/Split/Source).

use crate::core::encoding::{Encoding, LineEnding};

const MAX_RECENT_FILES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
    Paper,
}

impl ThemeMode {
    pub fn from_config(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "paper" => Self::Paper,
            _ => Self::System,
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Paper => "paper",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentMode {
    System,
    Preset,
}

impl AccentMode {
    pub fn from_config(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "preset" => Self::Preset,
            _ => Self::System,
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Preset => "preset",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderMode {
    Reader,
    Split,
    Source,
}

impl ReaderMode {
    pub fn from_config(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "reader" => Self::Reader,
            "split" => Self::Split,
            _ => Self::Source,
        }
    }

    pub fn to_config(self) -> &'static str {
        match self {
            Self::Reader => "reader",
            Self::Split => "split",
            Self::Source => "source",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub font_name: String,
    pub font_size: i32,
    pub zoom_percent: i32,
    pub word_wrap: bool,
    pub status_bar: bool,
    pub show_line_numbers: bool,
    pub show_outline: bool,
    pub auto_save: bool,
    pub auto_save_delay_ms: u32,
    pub sync_scroll: bool,
    pub zero_prompt_session: bool,
    pub spellcheck_enabled: bool,
    pub mask_secrets: bool,
    pub scratchpad_recovery_ms: u32,
    pub theme: ThemeMode,
    pub accent_mode: AccentMode,
    pub reader_mode: ReaderMode,
    pub default_encoding: Encoding,
    pub default_line_ending: LineEnding,
    pub window_x: i32,
    pub window_y: i32,
    pub window_w: i32,
    pub window_h: i32,
    pub recent_files: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_name: "Cascadia Mono".to_owned(),
            font_size: 11,
            zoom_percent: 100,
            word_wrap: true,
            status_bar: true,
            show_line_numbers: true,
            show_outline: true,
            auto_save: false,
            auto_save_delay_ms: 1000,
            sync_scroll: true,
            zero_prompt_session: true,
            spellcheck_enabled: true,
            mask_secrets: true,
            scratchpad_recovery_ms: 500,
            theme: ThemeMode::System,
            accent_mode: AccentMode::System,
            reader_mode: ReaderMode::Reader,
            default_encoding: Encoding::Utf8,
            default_line_ending: LineEnding::Crlf,
            window_x: 120,
            window_y: 80,
            window_w: 1120,
            window_h: 760,
            recent_files: Vec::new(),
        }
    }
}

impl Settings {
    /// Parses an INI string into `Settings`, clamping numeric values to safe bounds.
    pub fn parse_ini(ini: &str) -> Self {
        let mut s = Self::default();
        let mut section = String::new();
        for raw_line in ini.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if section == "recent" {
                if !val.is_empty() && s.recent_files.len() < MAX_RECENT_FILES {
                    s.recent_files.push(val.to_owned());
                }
                continue;
            }
            match key.as_str() {
                "font_name" if !val.is_empty() => s.font_name = val.chars().take(64).collect(),
                "font_size" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.font_size = n.clamp(8, 72);
                    }
                }
                "zoom_percent" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.zoom_percent = n.clamp(25, 500);
                    }
                }
                "word_wrap" => s.word_wrap = parse_bool(val, s.word_wrap),
                "status_bar" => s.status_bar = parse_bool(val, s.status_bar),
                "show_line_numbers" => s.show_line_numbers = parse_bool(val, s.show_line_numbers),
                "show_outline" => s.show_outline = parse_bool(val, s.show_outline),
                "auto_save" => s.auto_save = parse_bool(val, s.auto_save),
                "auto_save_delay_ms" => {
                    if let Ok(n) = val.parse::<u32>() {
                        s.auto_save_delay_ms = n.clamp(250, 60_000);
                    }
                }
                "sync_scroll" => s.sync_scroll = parse_bool(val, s.sync_scroll),
                "zero_prompt_session" => {
                    s.zero_prompt_session = parse_bool(val, s.zero_prompt_session);
                }
                "spellcheck_enabled" => {
                    s.spellcheck_enabled = parse_bool(val, s.spellcheck_enabled);
                }
                "mask_secrets" => {
                    s.mask_secrets = parse_bool(val, s.mask_secrets);
                }
                "scratchpad_recovery_ms" => {
                    if let Ok(n) = val.parse::<u32>() {
                        s.scratchpad_recovery_ms = n.clamp(100, 30_000);
                    }
                }
                "theme" => s.theme = ThemeMode::from_config(val),
                "accent_mode" => s.accent_mode = AccentMode::from_config(val),
                "reader_mode" => s.reader_mode = ReaderMode::from_config(val),
                "default_encoding" => s.default_encoding = Encoding::from_config(val),
                "default_line_ending" => s.default_line_ending = LineEnding::from_config(val),
                "window_x" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.window_x = n.clamp(-3200, 7680);
                    }
                }
                "window_y" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.window_y = n.clamp(-3200, 4320);
                    }
                }
                "window_w" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.window_w = n.clamp(320, 7680);
                    }
                }
                "window_h" => {
                    if let Ok(n) = val.parse::<i32>() {
                        s.window_h = n.clamp(240, 4320);
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// Serializes `Settings` into a clean INI string.
    pub fn to_ini(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str("[general]\n");
        out.push_str(&format!(
            "font_name={}\n",
            self.font_name.replace(['\r', '\n'], "")
        ));
        out.push_str(&format!("font_size={}\n", self.font_size.clamp(8, 72)));
        out.push_str(&format!(
            "zoom_percent={}\n",
            self.zoom_percent.clamp(25, 500)
        ));
        out.push_str(&format!("word_wrap={}\n", self.word_wrap));
        out.push_str(&format!("status_bar={}\n", self.status_bar));
        out.push_str(&format!("show_line_numbers={}\n", self.show_line_numbers));
        out.push_str(&format!("show_outline={}\n", self.show_outline));
        out.push_str(&format!("auto_save={}\n", self.auto_save));
        out.push_str(&format!(
            "auto_save_delay_ms={}\n",
            self.auto_save_delay_ms.clamp(250, 60_000)
        ));
        out.push_str(&format!("sync_scroll={}\n", self.sync_scroll));
        out.push_str(&format!(
            "zero_prompt_session={}\n",
            self.zero_prompt_session
        ));
        out.push_str(&format!("spellcheck_enabled={}\n", self.spellcheck_enabled));
        out.push_str(&format!("mask_secrets={}\n", self.mask_secrets));
        out.push_str(&format!(
            "scratchpad_recovery_ms={}\n",
            self.scratchpad_recovery_ms.clamp(100, 30_000)
        ));
        out.push_str(&format!("theme={}\n", self.theme.to_config()));
        out.push_str(&format!("accent_mode={}\n", self.accent_mode.to_config()));
        out.push_str(&format!("reader_mode={}\n", self.reader_mode.to_config()));
        out.push_str(&format!(
            "default_encoding={}\n",
            self.default_encoding.to_config()
        ));
        out.push_str(&format!(
            "default_line_ending={}\n",
            self.default_line_ending.to_config()
        ));
        out.push_str(&format!("window_x={}\n", self.window_x.clamp(-3200, 7680)));
        out.push_str(&format!("window_y={}\n", self.window_y.clamp(-3200, 4320)));
        out.push_str(&format!("window_w={}\n", self.window_w.clamp(320, 7680)));
        out.push_str(&format!("window_h={}\n", self.window_h.clamp(240, 4320)));
        out.push_str("\n[recent]\n");
        for (idx, path) in self.recent_files.iter().take(MAX_RECENT_FILES).enumerate() {
            let clean = path.replace(['\r', '\n'], "");
            out.push_str(&format!("file{idx}={clean}\n"));
        }
        out
    }

    /// Adds a path to the front of the MRU list, deduplicating case-insensitively.
    pub fn add_recent(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_files
            .retain(|existing| !existing.eq_ignore_ascii_case(trimmed));
        self.recent_files.insert(0, trimmed.to_owned());
        self.recent_files.truncate(MAX_RECENT_FILES);
    }
}

/// Adjusts zoom percentage (`25..=500`) in 10% increments from a Win32 mouse-wheel delta.
/// Handles both standard 120-unit notches and high-resolution touchpad sub-notch deltas.
pub fn step_zoom(current: i32, wheel_delta: i16) -> i32 {
    if wheel_delta == 0 {
        return current.clamp(25, 500);
    }
    let raw_notches = (wheel_delta as i32) / 120;
    let notches = if raw_notches == 0 {
        if wheel_delta > 0 {
            1
        } else {
            -1
        }
    } else {
        raw_notches
    };
    (current + notches * 10).clamp(25, 500)
}

fn parse_bool(val: &str, default: bool) -> bool {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_show_line_numbers_default_true_and_ini_round_trip() {
        let def = Settings::default();
        assert!(def.show_line_numbers);
        let mut custom = def;
        custom.show_line_numbers = false;
        let ini = custom.to_ini();
        assert!(ini.contains("show_line_numbers=false"));
        let parsed = Settings::parse_ini(&ini);
        assert!(!parsed.show_line_numbers);
    }
}
