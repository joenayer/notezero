//! Linux GTK 3 OS Spellcheck (`F7`) powered by `core::spellcheck`.
//!
//! Uses system word lists (`/usr/share/dict/words`, `american-english`, `british-english`)
//! with Damerau-Levenshtein ranked suggestions, falling back to `hunspell -a` / `aspell -a`
//! if no word list is installed. Zero external crates, 0 B Win64 PE impact.

use std::ffi::c_int;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static SYSTEM_DICT: OnceLock<Option<SpellDictionary>> = OnceLock::new();
static SPELLCHECK_ACTIVE: AtomicBool = AtomicBool::new(false);

struct SpellcheckGuard;
impl Drop for SpellcheckGuard {
    fn drop(&mut self) {
        SPELLCHECK_ACTIVE.store(false, Ordering::SeqCst);
    }
}

fn cached_system_dictionary() -> Option<&'static SpellDictionary> {
    SYSTEM_DICT.get_or_init(load_system_dictionary).as_ref()
}

use notezero::core::compact_sort_by;
use notezero::core::spellcheck::{
    apply_spell_correction, extract_prose_words, should_spellcheck_path, SpellIssue,
};

use crate::linux::gtk_ffi::cstr;
use crate::linux::reader_interactive::{record_undo_transition, set_status_notice};
use crate::linux::{fold_gutter_gtk, session_io, source_highlight, LinuxApp};

const MAX_DICT_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SUGGESTIONS: usize = 5;
const DICT_CANDIDATES: &[&str] = &[
    "/usr/share/dict/words",
    "/usr/share/dict/american-english",
    "/usr/share/dict/british-english",
];

const RESP_STOP: c_int = 0;
const RESP_REPLACE: c_int = 1;
const RESP_IGNORE: c_int = 2;

/// Case-insensitive word dictionary backed by a sorted, deduplicated word list.
#[derive(Debug, Default, Clone)]
pub(crate) struct SpellDictionary {
    words: Vec<String>,
}

impl SpellDictionary {
    /// Builds a normalized, sorted, deduplicated dictionary from `iter`.
    pub(crate) fn from_words<I: IntoIterator<Item = S>, S: AsRef<str>>(iter: I) -> Self {
        let mut words: Vec<String> = iter
            .into_iter()
            .filter_map(|s| {
                let t = s.as_ref().trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_lowercase())
                }
            })
            .collect();
        compact_sort_by(&mut words, |a, b| a.cmp(b));
        words.dedup();
        Self { words }
    }

    /// Returns `true` when `word` (or its lowercase form) is present in the dictionary.
    pub(crate) fn contains(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        if self.words.binary_search(&lower).is_ok() {
            return true;
        }
        // Accept common possessive `'s` when the base noun is in the dictionary.
        if let Some(stem) = lower.strip_suffix("'s") {
            if !stem.is_empty() && self.words.binary_search(&stem.to_owned()).is_ok() {
                return true;
            }
        }
        false
    }
}

/// Loads the first available Linux system word list (bounded to 8 MiB).
pub(crate) fn load_system_dictionary() -> Option<SpellDictionary> {
    for path_str in DICT_CANDIDATES {
        let Ok(file) = std::fs::File::open(Path::new(path_str)) else {
            continue;
        };
        let Ok(md) = file.metadata() else {
            continue;
        };
        if !md.is_file() || md.len() > MAX_DICT_FILE_BYTES {
            continue;
        }
        let mut raw = String::new();
        let ok = file
            .take(MAX_DICT_FILE_BYTES + 1)
            .read_to_string(&mut raw)
            .is_ok();
        if !ok || raw.len() as u64 > MAX_DICT_FILE_BYTES {
            continue;
        }
        let dict = SpellDictionary::from_words(raw.lines());
        if !dict.words.is_empty() {
            return Some(dict);
        }
    }
    None
}

/// Optimal String Alignment (Damerau-Levenshtein) distance bounded by `max_dist`.
fn damerau_levenshtein(a: &[char], b: &[char]) -> usize {
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev2 = vec![0usize; m + 1];
    let mut prev1: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];
    for i in 1..=n {
        curr[0] = i;
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(prev2[j - 2] + 1);
            }
            curr[j] = best;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[m]
}

fn match_case(original: &str, suggestion: &str) -> String {
    let mut chars = original.chars();
    let Some(first) = chars.next() else {
        return suggestion.to_owned();
    };
    let rest: Vec<char> = chars.collect();
    if first.is_uppercase() && !rest.is_empty() && rest.iter().all(|c| !c.is_lowercase()) {
        return suggestion.to_uppercase();
    }
    if first.is_uppercase() {
        let mut s_chars = suggestion.chars();
        if let Some(sf) = s_chars.next() {
            let mut out = String::new();
            for uc in sf.to_uppercase() {
                out.push(uc);
            }
            out.push_str(s_chars.as_str());
            return out;
        }
    }
    suggestion.to_owned()
}

/// Suggests up to `limit` dictionary corrections for `word` ranked by edit distance.
pub(crate) fn suggest_corrections(dict: &SpellDictionary, word: &str, limit: usize) -> Vec<String> {
    if limit == 0 || dict.words.is_empty() {
        return Vec::new();
    }
    let lower = word.to_lowercase();
    let target: Vec<char> = lower.chars().collect();
    let tlen = target.len();
    let max_dist = if tlen <= 4 { 1 } else { 2 };
    let mut scored: Vec<(usize, usize, &str)> = Vec::new();
    let mut cchars: Vec<char> = Vec::new();
    for cand in &dict.words {
        if cand.contains('\'') && !lower.contains('\'') {
            continue;
        }
        cchars.clear();
        cchars.extend(cand.chars());
        if cchars.len().abs_diff(tlen) > max_dist {
            continue;
        }
        let dist = damerau_levenshtein(&target, &cchars);
        if dist > 0 && dist <= max_dist {
            scored.push((
                dist,
                usize::from(cchars.first() != target.first()),
                cand.as_str(),
            ));
        }
    }
    compact_sort_by(&mut scored, |a, b| a.cmp(b));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, w)| match_case(word, w))
        .collect()
}

/// Parses a single `hunspell -a` / `aspell -a` output line into `(misspelled, suggestions)`.
pub(crate) fn parse_ispell_line(line: &str) -> Option<(String, Vec<String>)> {
    if let Some(rest) = line.strip_prefix("& ") {
        let (meta, suggs_raw) = rest.split_once(':')?;
        let word = meta.split_whitespace().next()?.to_owned();
        let suggs = suggs_raw
            .split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .take(MAX_SUGGESTIONS)
            .collect();
        return Some((word, suggs));
    }
    if let Some(rest) = line.strip_prefix("# ") {
        let word = rest.split_whitespace().next()?.to_owned();
        return Some((word, Vec::new()));
    }
    None
}

/// Checks `text` against `dict` (skipping `ignored` case-insensitively) up to `max_issues`.
pub(crate) fn check_text_with_dict(
    text: &str,
    dict: &SpellDictionary,
    ignored: &[String],
    max_issues: usize,
) -> Vec<SpellIssue> {
    let mut issues = Vec::new();
    for span in extract_prose_words(text) {
        if issues.len() >= max_issues {
            break;
        }
        let lower = span.word.to_lowercase();
        if ignored.iter().any(|ig| ig.to_lowercase() == lower) {
            continue;
        }
        if !dict.contains(&span.word) {
            let suggestions = suggest_corrections(dict, &span.word, MAX_SUGGESTIONS);
            issues.push(SpellIssue {
                byte_start: span.byte_start,
                byte_end: span.byte_end,
                line: span.line,
                col: span.col,
                word: span.word,
                suggestions,
            });
        }
    }
    issues
}

fn check_text_via_cli(
    text: &str,
    ignored: &[String],
    max_issues: usize,
) -> Result<Vec<SpellIssue>, String> {
    let spans = extract_prose_words(text);
    if spans.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = String::new();
    for sp in &spans {
        if sp.word.contains(['\r', '\n']) {
            continue;
        }
        input.push('^');
        input.push_str(&sp.word);
        input.push('\n');
    }
    for bin in ["hunspell", "aspell"] {
        let Ok(mut child) = Command::new(bin)
            .arg("-a")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let writer = child.stdin.take().map(|mut stdin| {
            let payload = input.clone();
            std::thread::spawn(move || {
                let _ = stdin.write_all(payload.as_bytes());
            })
        });
        let output = child.wait_with_output();
        if let Some(handle) = writer {
            let _ = handle.join();
        }
        let Ok(output) = output else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut parsed = Vec::new();
        for line in stdout.lines().skip(1) {
            if let Some((w, suggs)) = parse_ispell_line(line) {
                parsed.push((w, suggs));
            }
        }
        let mut issues = Vec::new();
        for sp in spans {
            if issues.len() >= max_issues {
                break;
            }
            let sp_lower = sp.word.to_lowercase();
            if ignored.iter().any(|ig| ig.to_lowercase() == sp_lower) {
                continue;
            }
            if let Some((_, suggs)) = parsed.iter().find(|(w, _)| w.to_lowercase() == sp_lower) {
                issues.push(SpellIssue {
                    byte_start: sp.byte_start,
                    byte_end: sp.byte_end,
                    line: sp.line,
                    col: sp.col,
                    word: sp.word,
                    suggestions: suggs.clone(),
                });
            }
        }
        return Ok(issues);
    }
    Err("No Linux dictionary found (install wamerican, hunspell, or aspell).".to_owned())
}

/// Formats the body text displayed inside the GTK 3 Spellcheck dialog.
pub(crate) fn format_spell_dialog_body(issue: &SpellIssue) -> String {
    let top = issue
        .suggestions
        .first()
        .map(String::as_str)
        .unwrap_or("(no suggestions)");
    let alts = if issue.suggestions.len() > 1 {
        format!("\nOther suggestions: {}", issue.suggestions[1..].join(", "))
    } else {
        String::new()
    };
    format!(
        "Line {}, Col {}: \"{}\"\n\nSuggested replacement: \"{}\"{}",
        issue.line, issue.col, issue.word, top, alts
    )
}

/// Toggles `app.spellcheck_enabled` and updates the status bar notice.
pub(crate) unsafe fn toggle_spellcheck_active(app: &mut LinuxApp) {
    app.spellcheck_enabled = !app.spellcheck_enabled;
    let msg = if app.spellcheck_enabled {
        "OS Spellcheck enabled (press F7 to check)"
    } else {
        "OS Spellcheck disabled for code files"
    };
    set_status_notice(app, msg);
    crate::linux::settings_io_gtk::persist_settings(app);
}

/// Runs interactive GTK 3 spellcheck (`F7`) over the active tab.
pub(crate) unsafe fn run_spellcheck_active_tab(app: &mut LinuxApp) {
    if SPELLCHECK_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let _active_guard = SpellcheckGuard;

    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].read_only {
        set_status_notice(app, "Document is read-only — cannot spellcheck.");
        return;
    }
    let path_hint = app.tabs[idx].path.clone();
    if !app.spellcheck_enabled && !should_spellcheck_path(path_hint.as_deref()) {
        set_status_notice(
            app,
            "Spellcheck disabled for code files (enable via Command Palette).",
        );
        return;
    }

    let target_view = app.tabs[idx].src_view;
    let dict_opt = cached_system_dictionary();
    let mut ignored: Vec<String> = Vec::new();
    let mut replaced = 0usize;
    let mut issues_found = 0usize;
    let mut cancelled = false;
    let mut hit_cap = false;

    for step in 0..32usize {
        let Some(cur_idx) = app.tabs.iter().position(|t| t.src_view == target_view) else {
            break;
        };
        if app.tabs[cur_idx].read_only {
            break;
        }
        let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[cur_idx]);
        let issues = if let Some(dict) = dict_opt {
            check_text_with_dict(&text, dict, &ignored, 1)
        } else {
            match check_text_via_cli(&text, &ignored, 1) {
                Ok(v) => v,
                Err(err) => {
                    set_status_notice(app, &err);
                    return;
                }
            }
        };
        let Some(issue) = issues.into_iter().next() else {
            break;
        };
        issues_found += 1;

        let body = format_spell_dialog_body(&issue);
        let dlg = (app.gtk.gtk_dialog_new)();
        let title = cstr("Spellcheck (F7)");
        (app.gtk.gtk_window_set_title)(dlg, title.as_ptr());
        (app.gtk.gtk_window_set_transient_for)(dlg, app.window);
        let area = (app.gtk.gtk_dialog_get_content_area)(dlg);
        let body_c = cstr(&body);
        let lbl = (app.gtk.gtk_label_new)(body_c.as_ptr());
        (app.gtk.gtk_box_pack_start)(area, lbl, 1, 1, 12);
        if !issue.suggestions.is_empty() {
            let rep_c = cstr("Replace");
            (app.gtk.gtk_dialog_add_button)(dlg, rep_c.as_ptr(), RESP_REPLACE);
        }
        let ign_c = cstr("Ignore");
        (app.gtk.gtk_dialog_add_button)(dlg, ign_c.as_ptr(), RESP_IGNORE);
        let stop_c = cstr("Stop");
        (app.gtk.gtk_dialog_add_button)(dlg, stop_c.as_ptr(), RESP_STOP);
        (app.gtk.gtk_widget_show_all)(dlg);
        let resp = (app.gtk.gtk_dialog_run)(dlg);
        (app.gtk.gtk_widget_destroy)(dlg);

        if resp == RESP_REPLACE {
            let Some(cur_idx) = app.tabs.iter().position(|t| t.src_view == target_view) else {
                break;
            };
            if app.tabs[cur_idx].read_only {
                break;
            }
            let live_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[cur_idx]);
            if live_text != text {
                break;
            }
            if let Some(top) = issue.suggestions.first() {
                let updated = apply_spell_correction(&text, &issue, top);
                if updated != text {
                    if !app.tabs[cur_idx].fold.collapsed_lines().is_empty() {
                        app.tabs[cur_idx].fold.unfold_all();
                    }
                    app.tabs[cur_idx].full_text = updated.clone();
                    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[cur_idx].src_view);
                    {
                        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
                        app.gtk.write_buffer(src_buf, &updated);
                    }
                    source_highlight::refresh_tab_syntax(app, cur_idx);
                    fold_gutter_gtk::queue_gutter_redraw(app, cur_idx);
                    record_undo_transition(&mut app.tabs[cur_idx], &text, &updated);
                    app.tabs[cur_idx].dirty =
                        !app.tabs[cur_idx].undo.is_at_saved() || app.tabs[cur_idx].meta_dirty;
                    app.last_find_char_offset = None;
                    app.refresh_reader_and_status(cur_idx);
                    session_io::mark_session_dirty(app);
                    replaced += 1;
                }
            }
        } else if resp == RESP_IGNORE {
            ignored.push(issue.word.to_lowercase());
        } else {
            cancelled = true;
            break;
        }
        if step == 31 {
            hit_cap = true;
        }
    }

    let noun = if replaced == 1 { "word" } else { "words" };
    let msg = if issues_found == 0 {
        "No spelling issues found.".to_owned()
    } else if cancelled {
        if replaced == 0 {
            "Spellcheck cancelled.".to_owned()
        } else {
            format!("Spellcheck cancelled — replaced {replaced} {noun}.")
        }
    } else if hit_cap {
        format!("Spellcheck paused after 32 issues — replaced {replaced} {noun}.")
    } else if replaced == 0 {
        "Spellcheck complete — no replacements made.".to_owned()
    } else {
        format!("Spellcheck complete — replaced {replaced} {noun}.")
    };
    set_status_notice(app, &msg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::spellcheck::apply_spell_correction;

    fn sample_dict() -> SpellDictionary {
        SpellDictionary::from_words(
            "hello world receive receipt release document rust markdown spellcheck note notes this"
                .split_whitespace(),
        )
    }

    #[test]
    fn spell_dictionary_checks_words_case_insensitively_and_skips_code() {
        let dict = sample_dict();
        assert!(dict.contains("Hello"));
        assert!(dict.contains("WORLD"));
        assert!(dict.contains("world's"));
        assert!(!dict.contains("helo"));

        let text =
            "Hello world!\n`helo` snake_case_ident https://example.com/wrld\nRecieve this documnt.";
        let issues = check_text_with_dict(text, &dict, &[], 16);
        let words: Vec<&str> = issues.iter().map(|i| i.word.as_str()).collect();
        assert_eq!(words, vec!["Recieve", "documnt"]);
        assert_eq!(issues[0].line, 3);
        assert_eq!(issues[0].col, 1);
    }

    #[test]
    fn suggest_corrections_ranks_edit_distance_and_preserves_case() {
        let dict = sample_dict();
        let sugg_title = suggest_corrections(&dict, "Recieve", 3);
        assert_eq!(sugg_title.first().map(String::as_str), Some("Receive"));

        let sugg_lower = suggest_corrections(&dict, "documnt", 3);
        assert_eq!(sugg_lower.first().map(String::as_str), Some("document"));

        let sugg_upper = suggest_corrections(&dict, "HELO", 3);
        assert_eq!(sugg_upper.first().map(String::as_str), Some("HELLO"));
    }

    #[test]
    fn parse_ispell_line_extracts_misspelled_suggestions_and_ignores_ok() {
        assert_eq!(parse_ispell_line("*"), None);
        assert_eq!(parse_ispell_line("+ ROOT"), None);
        assert_eq!(parse_ispell_line("@(#) International Ispell"), None);
        let expected: Vec<String> = ["receive", "relieved", "relieve"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            parse_ispell_line("& recieve 3 0: receive, relieved, relieve"),
            Some(("recieve".to_owned(), expected))
        );
        assert_eq!(
            parse_ispell_line("# zzzqqq 0"),
            Some(("zzzqqq".to_owned(), Vec::new()))
        );
    }

    #[test]
    fn check_text_with_dict_applies_corrections_and_respects_ignored_words() {
        let dict = sample_dict();
        let text = "Helo world, recieve note.";
        let ignored = vec!["helo".to_owned()];
        let issues = check_text_with_dict(text, &dict, &ignored, 8);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].word, "recieve");
        let fixed = apply_spell_correction(text, &issues[0], &issues[0].suggestions[0]);
        assert_eq!(fixed, "Helo world, receive note.");
    }

    #[test]
    fn format_spell_dialog_body_includes_location_word_and_suggestions() {
        let mk = |line, col, word: &str, s: &[&str]| SpellIssue {
            byte_start: 0,
            byte_end: word.len(),
            line,
            col,
            word: word.to_owned(),
            suggestions: s.iter().map(|x| (*x).to_owned()).collect(),
        };
        let body = format_spell_dialog_body(&mk(2, 5, "Recieve", &["Receive", "Receipt"]));
        assert!(body.contains("Line 2, Col 5") && body.contains("Recieve"));
        assert!(body.contains("Receive") && body.contains("Receipt"));
        assert!(format_spell_dialog_body(&mk(1, 1, "zzzqqq", &[])).contains("(no suggestions)"));
        assert!(check_text_with_dict("", &sample_dict(), &[], 8).is_empty());
        assert!(check_text_with_dict("Recieve", &sample_dict(), &[], 0).is_empty());
        assert!(check_text_with_dict("Über", &sample_dict(), &["über".to_owned()], 8).is_empty());
    }
}
