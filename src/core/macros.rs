//! Pure-Rust Macro Record, Playback, and `.nzmacro` Serialization engine (zero `unsafe`, zero panics).

use crate::core::agent_tools::{clean_ai_output, format_json_pretty};
use crate::core::bookmarks::{delete_bookmarked_lines, delete_unbookmarked_lines, BookmarkSet};
use crate::core::search::{replace_all_mode_bounded, SearchMode, SearchOptions};
use crate::core::text_ops::{
    convert_case, remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
    TextCase,
};

/// Upper bound on macro repeat count to prevent accidental infinite CPU loops.
pub const MAX_MACRO_REPEAT: usize = 10_000;
/// Hard byte cap (16 MiB) on macro playback output to prevent exponential OOM expansion (#90).
pub const MAX_MACRO_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Line-level macro operations backed by `src/core/text_ops.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroLineOp {
    SortAsc,
    SortDesc,
    Dedupe,
    RemoveEmpty,
    TrimTrailing,
}

/// Atomic recordable editor operation inside a NoteZero macro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroStep {
    LineOp(MacroLineOp),
    CaseConvert(TextCase),
    CleanAi,
    FormatJson,
    ReplaceAll {
        query: String,
        replacement: String,
        case_sensitive: bool,
        whole_word: bool,
        mode: SearchMode,
    },
    DeleteBookmarkedLines,
    DeleteUnbookmarkedLines,
}

/// Named sequence of recorded macro steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<MacroStep>,
}

/// Stateful macro recorder stored on `AppState` (or used headlessly).
#[derive(Debug, Default, Clone)]
pub struct MacroRecorder {
    recording: bool,
    buffer: Vec<MacroStep>,
    last: Option<Macro>,
}

impl MacroRecorder {
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn start(&mut self) {
        self.buffer.clear();
        self.recording = true;
    }

    pub fn record(&mut self, step: MacroStep) {
        if self.recording {
            self.buffer.push(step);
        }
    }

    pub fn stop(&mut self, name: &str) -> Macro {
        self.recording = false;
        let m = Macro {
            name: if name.trim().is_empty() {
                "last_macro".to_string()
            } else {
                name.trim().to_string()
            },
            steps: std::mem::take(&mut self.buffer),
        };
        if !m.steps.is_empty() {
            self.last = Some(m.clone());
        }
        m
    }

    pub fn set_last(&mut self, m: Macro) {
        self.last = Some(m);
    }

    pub fn last_macro(&self) -> Option<&Macro> {
        self.last.as_ref()
    }
}

/// Replays `m` against `text` `repeat` times (clamped to `MAX_MACRO_REPEAT`), aborting with an
/// explicit error before output exceeds `max_output_bytes`. Leaves `bookmarks` untouched on error.
pub fn replay_macro_checked(
    text: &str,
    m: &Macro,
    repeat: usize,
    bookmarks: &mut BookmarkSet,
    max_output_bytes: usize,
) -> Result<String, String> {
    let count = repeat.min(MAX_MACRO_REPEAT);
    if count == 0 || m.steps.is_empty() {
        return Ok(text.to_owned());
    }
    if text.len() > max_output_bytes {
        return Err(format!(
            "Macro input ({} bytes) exceeds the {max_output_bytes}-byte output safety limit.",
            text.len()
        ));
    }
    let mut cur = text.to_owned();
    let mut working_bm = bookmarks.clone();
    for iter in 0..count {
        for step in &m.steps {
            cur =
                apply_step_checked(&cur, step, &mut working_bm, max_output_bytes).map_err(|e| {
                    format!(
                        "Macro '{}' aborted on iteration {}/{}: {e}",
                        m.name,
                        iter + 1,
                        count
                    )
                })?;
        }
    }
    *bookmarks = working_bm;
    Ok(cur)
}

/// Replays `m` against `text` `repeat` times (clamped to `MAX_MACRO_REPEAT`), enforcing
/// `MAX_MACRO_OUTPUT_BYTES` and returning the original `text` if the safety cap would be exceeded.
pub fn replay_macro(text: &str, m: &Macro, repeat: usize, bookmarks: &mut BookmarkSet) -> String {
    replay_macro_checked(text, m, repeat, bookmarks, MAX_MACRO_OUTPUT_BYTES)
        .unwrap_or_else(|_| text.to_owned())
}

fn apply_step_checked(
    text: &str,
    step: &MacroStep,
    bookmarks: &mut BookmarkSet,
    max_output_bytes: usize,
) -> Result<String, String> {
    let out = match step {
        MacroStep::LineOp(op) => match op {
            MacroLineOp::SortAsc => sort_lines(text, 0, text.len(), false).text,
            MacroLineOp::SortDesc => sort_lines(text, 0, text.len(), true).text,
            MacroLineOp::Dedupe => remove_duplicate_lines(text, 0, text.len()).0.text,
            MacroLineOp::RemoveEmpty => remove_empty_lines(text, 0, text.len()).0.text,
            MacroLineOp::TrimTrailing => trim_trailing_whitespace(text).0,
        },
        MacroStep::CaseConvert(kind) => convert_case(text, 0, text.len(), *kind).text,
        MacroStep::CleanAi => clean_ai_output(text).text,
        MacroStep::FormatJson => format_json_pretty(text).unwrap_or_else(|| text.to_owned()),
        MacroStep::ReplaceAll {
            query,
            replacement,
            case_sensitive,
            whole_word,
            mode,
        } => {
            let opts = SearchOptions {
                case_sensitive: *case_sensitive,
                whole_word: *whole_word,
                wrap_around: true,
            };
            return replace_all_mode_bounded(
                text,
                query,
                replacement,
                opts,
                *mode,
                max_output_bytes,
            )
            .map(|(s, _)| s);
        }
        MacroStep::DeleteBookmarkedLines => delete_bookmarked_lines(text, bookmarks),
        MacroStep::DeleteUnbookmarkedLines => delete_unbookmarked_lines(text, bookmarks),
    };
    if out.len() > max_output_bytes {
        return Err(format!(
            "Macro output ({} bytes) exceeds the {max_output_bytes}-byte safety limit.",
            out.len()
        ));
    }
    Ok(out)
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\p"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('p') => out.push('|'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Serializes a `Macro` into NoteZero's portable human-readable `.nzmacro` format.
pub fn serialize_macro(m: &Macro) -> String {
    let mut out = String::from("# NoteZero Macro v1\n");
    out.push_str("name=");
    out.push_str(&escape_field(&m.name));
    out.push('\n');
    for step in &m.steps {
        match step {
            MacroStep::LineOp(op) => {
                let tag = match op {
                    MacroLineOp::SortAsc => "sort_asc",
                    MacroLineOp::SortDesc => "sort_desc",
                    MacroLineOp::Dedupe => "dedupe",
                    MacroLineOp::RemoveEmpty => "remove_empty",
                    MacroLineOp::TrimTrailing => "trim_trailing",
                };
                out.push_str("line_op|");
                out.push_str(tag);
                out.push('\n');
            }
            MacroStep::CaseConvert(kind) => {
                let tag = match kind {
                    TextCase::Upper => "upper",
                    TextCase::Lower => "lower",
                    TextCase::Title => "title",
                };
                out.push_str("case|");
                out.push_str(tag);
                out.push('\n');
            }
            MacroStep::CleanAi => out.push_str("clean_ai\n"),
            MacroStep::FormatJson => out.push_str("format_json\n"),
            MacroStep::DeleteBookmarkedLines => out.push_str("bookmark|delete_bookmarked\n"),
            MacroStep::DeleteUnbookmarkedLines => out.push_str("bookmark|delete_unbookmarked\n"),
            MacroStep::ReplaceAll {
                query,
                replacement,
                case_sensitive,
                whole_word,
                mode,
            } => {
                let mode_tag = match mode {
                    SearchMode::Normal => "normal",
                    SearchMode::Extended => "extended",
                    SearchMode::Regex => "regex",
                };
                out.push_str("replace_all|");
                out.push_str(&escape_field(query));
                out.push('|');
                out.push_str(&escape_field(replacement));
                out.push('|');
                out.push(if *case_sensitive { '1' } else { '0' });
                out.push('|');
                out.push(if *whole_word { '1' } else { '0' });
                out.push('|');
                out.push_str(mode_tag);
                out.push('\n');
            }
        }
    }
    out
}

/// Parses a `.nzmacro` script into a `Macro`. Returns `None` if no valid steps exist.
pub fn parse_macro(input: &str) -> Option<Macro> {
    let mut name = String::from("macro");
    let mut steps = Vec::new();
    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("name=") {
            name = unescape_field(rest);
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        match parts.first().copied().unwrap_or("") {
            "line_op" => match parts.get(1).copied().unwrap_or("") {
                "sort_asc" => steps.push(MacroStep::LineOp(MacroLineOp::SortAsc)),
                "sort_desc" => steps.push(MacroStep::LineOp(MacroLineOp::SortDesc)),
                "dedupe" => steps.push(MacroStep::LineOp(MacroLineOp::Dedupe)),
                "remove_empty" => steps.push(MacroStep::LineOp(MacroLineOp::RemoveEmpty)),
                "trim_trailing" => steps.push(MacroStep::LineOp(MacroLineOp::TrimTrailing)),
                _ => {}
            },
            "case" => match parts.get(1).copied().unwrap_or("") {
                "upper" => steps.push(MacroStep::CaseConvert(TextCase::Upper)),
                "lower" => steps.push(MacroStep::CaseConvert(TextCase::Lower)),
                "title" => steps.push(MacroStep::CaseConvert(TextCase::Title)),
                _ => {}
            },
            "clean_ai" => steps.push(MacroStep::CleanAi),
            "format_json" => steps.push(MacroStep::FormatJson),
            "bookmark" => match parts.get(1).copied().unwrap_or("") {
                "delete_bookmarked" => steps.push(MacroStep::DeleteBookmarkedLines),
                "delete_unbookmarked" => steps.push(MacroStep::DeleteUnbookmarkedLines),
                _ => {}
            },
            "replace_all" if parts.len() >= 6 => {
                let mode = match parts[5] {
                    "extended" => SearchMode::Extended,
                    "regex" => SearchMode::Regex,
                    _ => SearchMode::Normal,
                };
                steps.push(MacroStep::ReplaceAll {
                    query: unescape_field(parts[1]),
                    replacement: unescape_field(parts[2]),
                    case_sensitive: parts[3] == "1",
                    whole_word: parts[4] == "1",
                    mode,
                });
            }
            _ => {}
        }
    }
    if steps.is_empty() {
        None
    } else {
        Some(Macro { name, steps })
    }
}
