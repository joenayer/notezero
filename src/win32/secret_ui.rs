//! Secret Shield UI (click-to-reveal / copy pill popup, Copy Redacted, View toggle)
//! and Status-Bar Selection Inspector (hex color, Unix timestamp, unambiguous Base64).

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenuEx, MF_STRING, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN,
};

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::commands_file::copy_text_to_clipboard;
use crate::win32::to_wide;
use notezero::core::secret_shield::redact_text;
use notezero::core::settings::ReaderMode;
use notezero::core::status_inspector::inspect_selection;

/// Opens a native 2-item context menu for a clicked Secret Shield pill in Reader View:
/// `Copy Secret` or `Reveal Secret` / `Hide Secret`.
pub(crate) fn handle_secret_pill_click(
    app: &mut AppState,
    id: usize,
    raw: &str,
    client_x: i32,
    client_y: i32,
) {
    let revealed = app.tab().reader.revealed_secrets.contains(&id);
    let mut pt = POINT {
        x: client_x,
        y: client_y,
    };
    let cmd = unsafe {
        ClientToScreen(app.hwnd, &mut pt);
        let menu = CreatePopupMenu();
        let copy_lbl = to_wide("Copy Secret");
        let toggle_lbl = to_wide(if revealed {
            "Hide Secret"
        } else {
            "Reveal Secret"
        });
        AppendMenuW(menu, MF_STRING, 1, copy_lbl.as_ptr());
        AppendMenuW(menu, MF_STRING, 2, toggle_lbl.as_ptr());
        let chosen = TrackPopupMenuEx(
            menu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            pt.x,
            pt.y,
            app.hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        chosen
    };
    match cmd {
        1 => {
            if copy_text_to_clipboard(app.hwnd, raw) {
                app.status_notice = Some(StatusNotice::info("Copied secret to clipboard"));
            } else {
                app.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
            }
            app.invalidate();
        }
        2 => {
            let reader = &mut app.tab_mut().reader;
            if let Some(pos) = reader.revealed_secrets.iter().position(|&x| x == id) {
                reader.revealed_secrets.remove(pos);
            } else {
                reader.revealed_secrets.push(id);
            }
            reader.invalidate_layout();
            app.invalidate();
        }
        _ => {}
    }
}

/// Copies the active document with all detected secrets replaced by `[REDACTED]`.
pub(crate) fn copy_redacted_active_tab(app: &mut AppState) {
    app.sync_from_editor();
    let (redacted, count) = redact_text(&app.tab().text);
    if copy_text_to_clipboard(app.hwnd, &redacted) {
        let msg = if count == 0 {
            "Copied text (no secrets detected)".to_owned()
        } else if count == 1 {
            "Copied redacted text (1 secret masked)".to_owned()
        } else {
            format!("Copied redacted text ({count} secrets masked)")
        };
        app.status_notice = Some(StatusNotice::info(msg));
    } else {
        app.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
    }
    app.invalidate();
}

/// Toggles Secret Shield (`settings.mask_secrets`) across all tabs and reparses the active tab.
pub(crate) fn toggle_mask_secrets(app: &mut AppState) {
    app.settings.mask_secrets = !app.settings.mask_secrets;
    let mask = app.settings.mask_secrets;
    let parse_now = app.settings.reader_mode != ReaderMode::Source;
    let active = app.active;
    for (idx, tab) in app.tabs.iter_mut().enumerate() {
        tab.reader.unmask_secrets = !mask;
        tab.reader.revealed_secrets.clear();
        tab.reader.ast_cache.invalidate();
        if idx == active {
            let saved_scroll = tab.reader.scroll_y;
            tab.reparse(parse_now);
            tab.reader.scroll_y = saved_scroll;
        } else {
            tab.doc = None;
        }
    }
    app.refresh_menus();
    app.status_notice = Some(StatusNotice::info(if mask {
        "Secret Shield: ON (detected secrets masked)"
    } else {
        "Secret Shield: OFF (showing raw secrets)"
    }));
    app.invalidate();
}

/// Inspects the current editor selection (when 1..=256 UTF-16 code units) for a hex color,
/// Unix timestamp, or unambiguous Base64 string and updates `app.selection_hint`.
/// Returns `true` if `app.selection_hint` changed.
pub(crate) fn update_selection_inspector(app: &mut AppState, start_u16: u32, end_u16: u32) -> bool {
    let next = if end_u16 > start_u16 && end_u16 - start_u16 <= 256 {
        let text = &app.tab().text;
        let s = utf16_crlf_to_utf8_lf(text, start_u16 as usize);
        let e = utf16_crlf_to_utf8_lf(text, end_u16 as usize);
        if s < e && e <= text.len() && text.is_char_boundary(s) && text.is_char_boundary(e) {
            inspect_selection(&text[s..e])
        } else {
            None
        }
    } else {
        None
    };
    if app.selection_hint != next {
        app.selection_hint = next;
        true
    } else {
        false
    }
}

/// Opens a clicked Reader View link: resolves `[[WikiLinks]]` internally into a NoteZero
/// tab, or opens safe external links via `ShellExecuteW` (blocking CVE-2026-20841 schemes).
fn jump_to_heading_anchor(app: &mut AppState, heading: &str) -> bool {
    if let Some(item) = app
        .tab()
        .outline
        .iter()
        .find(|o| notezero::core::wikilinks::heading_matches_anchor(&o.title, heading))
    {
        let line = item.source_line.max(1);
        app.jump_to_source_line(line);
        return true;
    }
    let fn_line = app.tab().doc.as_ref().and_then(|d| {
        d.blocks.iter().find_map(|b| match b {
            notezero::core::reader::DocBlock::List { items } => items.iter().find_map(|it| {
                let id = notezero::core::reader::footnote_anchor_id(it)?;
                (id.eq_ignore_ascii_case(heading) && it.source_line > 0).then_some(it.source_line)
            }),
            _ => None,
        })
    });
    if let Some(line) = fn_line {
        app.jump_to_source_line(line);
        true
    } else {
        false
    }
}

pub(crate) fn handle_reader_link_click(app: &mut AppState, url: &str) {
    if let Some(anchor) = url.strip_prefix('#') {
        if !jump_to_heading_anchor(app, anchor) {
            app.status_notice = Some(StatusNotice::warn(format!("Heading not found: #{anchor}")));
            app.invalidate();
        }
        return;
    }
    if let Some(target) = url.strip_prefix(notezero::core::wikilinks::WIKILINK_SCHEME) {
        let (note_target, heading_opt) = match target.split_once('#') {
            Some((n, h)) => (n.trim(), Some(h.trim())),
            None => (target.trim(), None),
        };
        if note_target.is_empty() {
            if let Some(heading) = heading_opt.filter(|h| !h.is_empty()) {
                if !jump_to_heading_anchor(app, heading) {
                    app.status_notice = Some(StatusNotice::warn(format!(
                        "Heading not found: [[#{heading}]]"
                    )));
                    app.invalidate();
                }
            }
            return;
        }
        let active_path = app.tab().path.as_deref().map(std::path::Path::new);
        let ws_root = app.parity.workspace.tree.root();
        if let Some(resolved) =
            notezero::core::wikilinks::resolve_wikilink(note_target, active_path, ws_root)
        {
            if let Some(s) = resolved.to_str() {
                if app.open_file(s, None) {
                    if let Some(heading) = heading_opt.filter(|h| !h.is_empty()) {
                        let _ = jump_to_heading_anchor(app, heading);
                    }
                }
            }
        } else {
            app.status_notice = Some(StatusNotice::warn(format!("Note not found: [[{target}]]")));
            app.invalidate();
        }
    } else if notezero::core::security::is_safe_link(url) {
        let verb = crate::win32::to_wide("open");
        let target = crate::win32::to_wide(url);
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                app.hwnd,
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW,
            );
        }
    } else {
        app.status_notice = Some(StatusNotice::warn(
            "Blocked untrusted link (CVE-2026-20841)",
        ));
        app.invalidate();
    }
}

fn utf16_crlf_to_utf8_lf(text: &str, target_u16: usize) -> usize {
    let mut u16_pos = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos >= target_u16 {
            return byte_idx;
        }
        u16_pos += if ch == '\n' { 2 } else { ch.len_utf16() };
    }
    text.len()
}

/// Collects lightweight backlinks to the active note for Command Palette navigation.
pub(crate) fn collect_backlink_items(app: &AppState) -> Vec<(String, String, usize)> {
    let Some(active_str) = app.tab().path.as_deref() else {
        return Vec::new();
    };
    let active_path = std::path::Path::new(active_str);
    let root = app
        .parity
        .workspace
        .tree
        .root()
        .or_else(|| active_path.parent());
    let Some(root_dir) = root else {
        return Vec::new();
    };
    notezero::core::wikilinks::find_backlinks(active_path, root_dir, 40)
        .into_iter()
        .filter_map(|b| {
            let p = b.full_path.to_str()?.to_owned();
            let label = format!("Backlink: {}:{} — {}", b.rel_path, b.line_1based, b.snippet);
            Some((label, p, b.line_1based))
        })
        .collect()
}

/// Collects Quick Open workspace files + `#tag` / `todo:` PKM items for the palette modal.
pub(crate) fn collect_quick_open_items(app: &AppState) -> Vec<(String, String, usize)> {
    let mut items: Vec<(String, String, usize)> = app
        .parity
        .workspace
        .tree
        .fuzzy_search_files("", 2000)
        .into_iter()
        .filter_map(|f| {
            f.full_path
                .to_str()
                .map(|p| (f.rel_path.clone(), p.to_owned(), 1))
        })
        .collect();
    if let Some(root) = app.parity.workspace.tree.root() {
        for item in notezero::core::wikilinks::scan_workspace_pkm_index(root, 400) {
            if let Some(p) = item.full_path.to_str() {
                items.push((item.label, p.to_owned(), item.line_1based));
            }
        }
    }
    items
}

/// Opens a file and jumps to a 1-based line number (used by Quick Open `todo:` & Backlinks).
pub(crate) fn open_file_at_line(app: &mut AppState, path: &str, line_1based: usize) {
    if line_1based <= 1 {
        app.open_file_async(path, None);
    } else if app.open_file(path, None) {
        app.jump_to_source_line(line_1based);
    }
}
