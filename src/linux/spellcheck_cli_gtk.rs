//! Linux spellcheck CLI fallback (`hunspell -a` / `aspell -a`), Damerau-Levenshtein
//! distance, case-preserving suggestion formatting, and interactive summary notices.

use std::io::Write;
use std::process::{Command, Stdio};

use notezero::core::spellcheck::{extract_prose_words, SpellIssue};

use crate::linux::spellcheck_gtk::parse_ispell_line;

/// Optimal String Alignment (Damerau-Levenshtein) edit distance between two char slices.
pub(crate) fn damerau_levenshtein(a: &[char], b: &[char]) -> usize {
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

/// Preserves ALLCAPS or Title Case from `original` when formatting a dictionary `suggestion`.
pub(crate) fn match_case(original: &str, suggestion: &str) -> String {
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

/// Checks `text` by spawning `hunspell -a` or `aspell -a` when no system word list is available.
pub(crate) fn check_text_via_cli(
    text: &str,
    ignored: &[String],
    max_issues: usize,
) -> Result<Vec<SpellIssue>, String> {
    if max_issues == 0 {
        return Ok(Vec::new());
    }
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

/// Formats the final status-bar notice after an interactive GTK 3 spellcheck session.
pub(crate) fn format_spellcheck_summary(
    issues_found: usize,
    replaced: usize,
    cancelled: bool,
    hit_cap: bool,
) -> String {
    let noun = if replaced == 1 { "word" } else { "words" };
    if issues_found == 0 {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_153_spellcheck_cli_helpers_distance_case_and_summary() {
        let chars = |s: &str| s.chars().collect::<Vec<char>>();
        assert_eq!(damerau_levenshtein(&chars(""), &chars("abc")), 3);
        assert_eq!(damerau_levenshtein(&chars("abc"), &chars("")), 3);
        assert_eq!(damerau_levenshtein(&chars("note"), &chars("note")), 0);
        assert_eq!(damerau_levenshtein(&chars("teh"), &chars("the")), 1);
        assert_eq!(damerau_levenshtein(&chars("café"), &chars("cafe")), 1);
        assert_eq!(damerau_levenshtein(&chars("kitten"), &chars("sitting")), 3);
        assert_eq!(damerau_levenshtein(&chars("cat"), &chars("cats")), 1);

        assert_eq!(match_case("", "hello"), "hello");
        assert_eq!(match_case("TEH", "the"), "THE");
        assert_eq!(match_case("Teh", "the"), "The");
        assert_eq!(match_case("I", "a"), "A");
        assert_eq!(match_case("teh", "the"), "the");

        assert_eq!(
            format_spellcheck_summary(0, 0, false, false),
            "No spelling issues found."
        );
        assert_eq!(
            format_spellcheck_summary(2, 0, true, false),
            "Spellcheck cancelled."
        );
        assert_eq!(
            format_spellcheck_summary(2, 1, true, false),
            "Spellcheck cancelled — replaced 1 word."
        );
        assert_eq!(
            format_spellcheck_summary(3, 2, true, false),
            "Spellcheck cancelled — replaced 2 words."
        );
        assert_eq!(
            format_spellcheck_summary(32, 0, false, true),
            "Spellcheck paused after 32 issues — replaced 0 words."
        );
        assert_eq!(
            format_spellcheck_summary(32, 1, false, true),
            "Spellcheck paused after 32 issues — replaced 1 word."
        );
        assert_eq!(
            format_spellcheck_summary(32, 2, false, true),
            "Spellcheck paused after 32 issues — replaced 2 words."
        );
        assert_eq!(
            format_spellcheck_summary(2, 0, false, false),
            "Spellcheck complete — no replacements made."
        );
        assert_eq!(
            format_spellcheck_summary(2, 1, false, false),
            "Spellcheck complete — replaced 1 word."
        );
        assert_eq!(
            format_spellcheck_summary(4, 3, false, false),
            "Spellcheck complete — replaced 3 words."
        );

        assert_eq!(check_text_via_cli("", &[], 5), Ok(Vec::new()));
        assert_eq!(check_text_via_cli("teh", &[], 0), Ok(Vec::new()));
    }
}
