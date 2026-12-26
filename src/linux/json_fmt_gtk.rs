//! Linux GTK 3 JSON Pretty-Print (`Ctrl+Shift+J`), Minify, and RFC 8259 / JSONC
//! Validator backed by `notezero::core::json_fmt`.

use notezero::core::json_fmt::{parse_and_format_json, strip_jsonc};
use notezero::core::macros::MacroStep;

use crate::linux::gtk_ffi::SuppressChangeGuard;
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::{fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp};

/// JSON transformation or validation operation exposed in the Linux Command Palette
/// and keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JsonTransformKind {
    Pretty,
    Minify,
    Validate,
}

/// Converts a UTF-8 byte offset in `input` to 1-based `(line, col)` character coordinates.
/// Clamps out-of-bounds or mid-codepoint offsets safely without panicking.
pub(crate) fn byte_offset_to_line_col(input: &str, byte_pos: usize) -> (usize, usize) {
    let mut clamped = byte_pos.min(input.len());
    while clamped > 0 && !input.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in input[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else if ch != '\r' {
            col += 1;
        }
    }
    (line, col)
}

/// Strips structural whitespace outside quoted JSON string literals in a single O(N) pass.
/// Assumes `input` has already been validated by `parse_and_format_json`.
pub(crate) fn minify_validated_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            let Some(ch) = input[i..].chars().next() else {
                break;
            };
            out.push(ch);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                if let Some(esc) = input[i..].chars().next() {
                    out.push(esc);
                    i += esc.len_utf8();
                }
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        } else {
            let Some(ch) = input[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Formats, minifies, or validates `input` using `core::json_fmt::{parse_and_format_json, strip_jsonc}`.
///
/// Returns `Ok((Some(transformed), status_notice))` when the buffer should be updated,
/// `Ok((None, status_notice))` for read-only validation or no-op formatting, or
/// `Err(diagnostic_notice)` with 1-based `(line, col)` location on syntax errors.
pub(crate) fn format_or_validate_json(
    input: &str,
    kind: JsonTransformKind,
) -> Result<(Option<String>, String), String> {
    if let Some(rest) = input.strip_prefix('\u{FEFF}') {
        if rest.trim().is_empty() {
            return Err("JSON validation failed: empty document".to_owned());
        }
        return Err("Invalid JSON (line 1, col 1): unexpected UTF-8 BOM".to_owned());
    }
    if input.trim().is_empty() {
        return Err("JSON validation failed: empty document".to_owned());
    }

    match parse_and_format_json(input) {
        Ok(pretty) => match kind {
            JsonTransformKind::Pretty => {
                if pretty == input {
                    Ok((None, "JSON already formatted".to_owned()))
                } else {
                    Ok((Some(pretty), "Formatted JSON (2-space indent)".to_owned()))
                }
            }
            JsonTransformKind::Minify => {
                let minified = minify_validated_json(&pretty);
                if minified == input {
                    Ok((None, "JSON already minified".to_owned()))
                } else {
                    Ok((Some(minified), "Minified JSON".to_owned()))
                }
            }
            JsonTransformKind::Validate => Ok((None, "Valid RFC 8259 JSON".to_owned())),
        },
        Err(strict_err) => {
            let cleaned = strip_jsonc(input);
            if cleaned.trim() != input.trim() {
                match parse_and_format_json(&cleaned) {
                    Ok(pretty) => {
                        return match kind {
                            JsonTransformKind::Pretty => Ok((
                                Some(pretty),
                                "Formatted JSONC -> JSON (2-space indent)".to_owned(),
                            )),
                            JsonTransformKind::Minify => Ok((
                                Some(minify_validated_json(&pretty)),
                                "Minified JSONC -> JSON".to_owned(),
                            )),
                            JsonTransformKind::Validate => Ok((
                                None,
                                "Valid JSONC (contains comments or trailing commas)".to_owned(),
                            )),
                        };
                    }
                    Err(cleaned_err) => {
                        return Err(format_json_error_with_location(
                            &cleaned,
                            &cleaned_err,
                            "Invalid JSONC",
                        ));
                    }
                }
            }
            Err(format_json_error_with_location(
                input,
                &strict_err,
                "Invalid JSON",
            ))
        }
    }
}

fn format_json_error_with_location(input: &str, err: &str, prefix: &str) -> String {
    if let Some((reason, pos_str)) = err.rsplit_once(" at byte ") {
        if let Ok(byte_pos) = pos_str.trim().parse::<usize>() {
            let (line, col) = byte_offset_to_line_col(input, byte_pos);
            return format!("{prefix} (line {line}, col {col}): {reason}");
        }
    }
    format!("{prefix}: {err}")
}

/// Runs Pretty-Print (`Ctrl+Shift+J`), Minify, or Validate JSON on the active Linux tab.
pub(crate) unsafe fn run_json_action_active(app: &mut LinuxApp, kind: JsonTransformKind) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if kind != JsonTransformKind::Validate && reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }

    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    match format_or_validate_json(&old_text, kind) {
        Err(err) => {
            set_status_notice(app, &err);
        }
        Ok((None, notice)) => {
            set_status_notice(app, &notice);
        }
        Ok((Some(new_text), notice)) => {
            if !app.tabs[idx].fold.collapsed_lines().is_empty() {
                app.tabs[idx].fold.unfold_all();
            }
            app.tabs[idx].full_text = new_text.clone();
            {
                let _suppress = SuppressChangeGuard::enter();
                app.gtk.write_buffer(src_buf, &new_text);
            }
            source_highlight::refresh_tab_syntax(app, idx);
            record_undo_transition(&mut app.tabs[idx], &old_text, &new_text);
            if kind == JsonTransformKind::Pretty && app.macro_recorder.is_recording() {
                app.macro_recorder.record(MacroStep::FormatJson);
            }
            app.last_find_char_offset = None;
            fold_gutter_gtk::queue_gutter_redraw(app, idx);
            app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
            app.refresh_reader_and_status(idx);
            session_io::mark_session_dirty(app);
            if app.find_visible {
                search_badge_gtk::refresh_find_badge_for_tab(app, idx);
            }
            set_status_notice(app, &notice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_json_fmt_pretty_minify_validate_and_diagnostics() {
        // 1. Empty / whitespace-only input returns explicit error.
        let empty_err = format_or_validate_json("   \n\t ", JsonTransformKind::Validate)
            .err()
            .unwrap_or_default();
        assert!(empty_err.contains("empty document"));

        // 2. Pretty-print compact JSON + no-op when already formatted.
        let compact = r#"{"b":1,"a":[true,null,"café \"x\" \\ y"]}"#;
        let (pretty_opt, pretty_msg) =
            format_or_validate_json(compact, JsonTransformKind::Pretty).unwrap_or_default();
        let pretty = pretty_opt.unwrap_or_default();
        assert_eq!(pretty_msg, "Formatted JSON (2-space indent)");
        assert!(pretty.contains("\n  \"b\": 1,\n"));
        assert!(pretty.contains(r#""café \"x\" \\ y""#));
        let (noop_opt, noop_msg) =
            format_or_validate_json(&pretty, JsonTransformKind::Pretty).unwrap_or_default();
        assert!(noop_opt.is_none());
        assert_eq!(noop_msg, "JSON already formatted");

        // 3. Minify pretty JSON preserving inner string spaces, escapes, and UTF-8.
        let (min_opt, min_msg) =
            format_or_validate_json(&pretty, JsonTransformKind::Minify).unwrap_or_default();
        let minified = min_opt.unwrap_or_default();
        assert_eq!(min_msg, "Minified JSON");
        assert_eq!(minified, compact);
        let (min_noop_opt, min_noop_msg) =
            format_or_validate_json(&minified, JsonTransformKind::Minify).unwrap_or_default();
        assert!(min_noop_opt.is_none());
        assert_eq!(min_noop_msg, "JSON already minified");

        // 4. Validate strict RFC 8259 JSON without mutating buffer.
        let (val_opt, val_msg) =
            format_or_validate_json(&minified, JsonTransformKind::Validate).unwrap_or_default();
        assert!(val_opt.is_none());
        assert_eq!(val_msg, "Valid RFC 8259 JSON");

        // 5. JSONC comments + trailing commas handled across Pretty, Minify, and Validate.
        let jsonc = "{\n  // line comment\n  \"k\": [1, 2, /* block */],\n}";
        let (jc_val_opt, jc_val_msg) =
            format_or_validate_json(jsonc, JsonTransformKind::Validate).unwrap_or_default();
        assert!(jc_val_opt.is_none());
        assert!(jc_val_msg.contains("Valid JSONC"));
        let (jc_pretty_opt, jc_pretty_msg) =
            format_or_validate_json(jsonc, JsonTransformKind::Pretty).unwrap_or_default();
        assert!(jc_pretty_msg.contains("JSONC"));
        assert_eq!(
            jc_pretty_opt.as_deref(),
            Some("{\n  \"k\": [\n    1,\n    2\n  ]\n}")
        );
        let (jc_min_opt, jc_min_msg) =
            format_or_validate_json(jsonc, JsonTransformKind::Minify).unwrap_or_default();
        assert!(jc_min_msg.contains("JSONC"));
        assert_eq!(jc_min_opt.as_deref(), Some("{\"k\":[1,2]}"));

        // 6. Invalid JSON reports 1-based line & col diagnostics (including CRLF & UTF-8).
        let bad_json = "{\r\n  \"café\": [\r\n    1,\r\n    @bad\r\n  ]\r\n}";
        let bad_err = format_or_validate_json(bad_json, JsonTransformKind::Validate)
            .err()
            .unwrap_or_default();
        assert!(
            bad_err.starts_with("Invalid JSON (line 4, col 5):"),
            "unexpected diagnostic: {bad_err}"
        );

        let trailing = "{\"a\":1} extra";
        let trail_err = format_or_validate_json(trailing, JsonTransformKind::Pretty)
            .err()
            .unwrap_or_default();
        assert!(trail_err.contains("line 1, col 9"));

        // 7. byte_offset_to_line_col safely clamps mid-UTF-8 and out-of-bounds offsets.
        let utf8 = "café\n🎉ok";
        assert_eq!(byte_offset_to_line_col(utf8, 0), (1, 1));
        assert_eq!(byte_offset_to_line_col(utf8, 4), (1, 4)); // mid 'é' snaps to byte 3
        assert_eq!(byte_offset_to_line_col(utf8, 999), (2, 4));

        // 8. Escaped backslash immediately before closing quote & comment-like strings.
        let tricky = r#"{"bs":"\\","url":"https://example.com","note":"/* not */","e":"🎉"}"#;
        let (tricky_pretty, _) =
            format_or_validate_json(tricky, JsonTransformKind::Pretty).unwrap_or_default();
        let (tricky_min, _) = format_or_validate_json(
            tricky_pretty.as_deref().unwrap_or(""),
            JsonTransformKind::Minify,
        )
        .unwrap_or_default();
        assert_eq!(tricky_min.as_deref(), Some(tricky));

        // 9. Invalid JSONC reports the post-strip syntax error line (not the valid line-1 comment).
        let bad_jsonc = "// header comment\n{\n  \"ok\": @bad\n}";
        let bad_jsonc_err = format_or_validate_json(bad_jsonc, JsonTransformKind::Validate)
            .err()
            .unwrap_or_default();
        assert!(
            bad_jsonc_err.starts_with("Invalid JSONC (line 3,"),
            "expected line 3 post-strip diagnostic, got: {bad_jsonc_err}"
        );

        // 10. Leading UTF-8 BOM handled explicitly.
        let bom_only = format_or_validate_json("\u{FEFF}  ", JsonTransformKind::Validate)
            .err()
            .unwrap_or_default();
        assert!(bom_only.contains("empty document"));
        let bom_json = format_or_validate_json("\u{FEFF}{\"a\":1}", JsonTransformKind::Validate)
            .err()
            .unwrap_or_default();
        assert!(bom_json.contains("UTF-8 BOM"));
    }
}
