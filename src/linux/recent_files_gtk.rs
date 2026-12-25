//! Linux GTK 3 Recent Files MRU tracking, `settings.ini` persistence, and Command Palette parity.
//!
//! Pure-Rust with zero extra crate dependencies and 0 B Win64 PE delta.

use std::io::ErrorKind;
use std::path::Path;

use notezero::core::command_palette::fuzzy_score;
use notezero::core::settings::Settings;

use crate::linux::palette_gtk::{
    filter_linux_palette_commands, score_linux_palette_command, LinuxCommandId,
    LinuxPaletteCommand, LINUX_PALETTE_COMMANDS,
};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::settings_io_gtk;
use crate::linux::LinuxApp;

/// Action executed when a row in the Linux Command Palette is activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinuxPaletteAction {
    Command(LinuxCommandId),
    OpenRecent(String),
}

/// Display row + executable action for the Linux Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxPaletteRow {
    pub(crate) label: String,
    pub(crate) action: LinuxPaletteAction,
}

/// Strips control characters (`\r`, `\n`, `\0`) that would corrupt INI lines or GTK C-strings,
/// preserving valid leading/trailing spaces in Linux filenames while rejecting blank-only input.
fn sanitize_recent_path(path: &str) -> String {
    let cleaned = path.replace(['\r', '\n', '\0'], "");
    if cleaned.trim().is_empty() {
        String::new()
    } else {
        cleaned
    }
}

/// Resolves a sanitized path to an absolute path so MRU entries remain valid across working dirs.
fn resolve_recent_path(path: &str) -> String {
    let clean = sanitize_recent_path(path);
    if clean.is_empty() {
        return String::new();
    }
    let p = Path::new(&clean);
    if p.is_absolute() {
        return clean;
    }
    if let Ok(canon) = std::fs::canonicalize(p) {
        if let Some(s) = canon.to_str() {
            return sanitize_recent_path(s);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let joined = cwd.join(p);
        if let Some(s) = joined.to_str() {
            return sanitize_recent_path(s);
        }
    }
    clean
}

fn format_command_label(cmd: &LinuxPaletteCommand) -> String {
    if cmd.shortcut.is_empty() {
        cmd.label.to_owned()
    } else {
        format!("{}   [{}]", cmd.label, cmd.shortcut)
    }
}

/// Formats a recent file path for display in the Command Palette (`Recent: <name>  —  <path>`).
pub(crate) fn format_recent_label(path: &str) -> String {
    let clean = sanitize_recent_path(path);
    if clean.is_empty() {
        return String::new();
    }
    let name = Path::new(&clean)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&clean);
    if name == clean || name.is_empty() {
        format!("Recent: {clean}")
    } else {
        format!("Recent: {name}  —  {clean}")
    }
}

fn score_recent_entry(trimmed: &str, q_lower: &str, clean: &str) -> Option<i32> {
    let name = Path::new(clean)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(clean);
    let score_name = fuzzy_score(trimmed, name);
    let score_path = fuzzy_score(trimmed, clean);
    let mut best = score_name.into_iter().chain(score_path).max()?;
    if name.to_ascii_lowercase().contains(q_lower) {
        best = best.saturating_add(500);
    } else if clean.to_ascii_lowercase().contains(q_lower) {
        best = best.saturating_add(200);
    }
    Some(best)
}

/// Fuzzy-filters static commands and MRU recent files for the Linux Command Palette.
pub(crate) fn filter_palette_actions(query: &str, recent_files: &[String]) -> Vec<LinuxPaletteRow> {
    if recent_files.is_empty() {
        return filter_linux_palette_commands(query)
            .into_iter()
            .map(|cmd| LinuxPaletteRow {
                label: format_command_label(cmd),
                action: LinuxPaletteAction::Command(cmd.id),
            })
            .collect();
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let mut rows = Vec::with_capacity(LINUX_PALETTE_COMMANDS.len() + recent_files.len());
        for cmd in LINUX_PALETTE_COMMANDS {
            rows.push(LinuxPaletteRow {
                label: format_command_label(cmd),
                action: LinuxPaletteAction::Command(cmd.id),
            });
        }
        for recent in recent_files {
            let clean = sanitize_recent_path(recent);
            let label = format_recent_label(&clean);
            if !label.is_empty() {
                rows.push(LinuxPaletteRow {
                    label,
                    action: LinuxPaletteAction::OpenRecent(clean),
                });
            }
        }
        return rows;
    }

    let q_lower = trimmed.to_ascii_lowercase();
    let mut scored: Vec<(i32, usize, LinuxPaletteRow)> = Vec::new();
    let mut order: usize = 0;

    for cmd in LINUX_PALETTE_COMMANDS {
        if let Some(best) = score_linux_palette_command(trimmed, &q_lower, cmd) {
            scored.push((
                best,
                order,
                LinuxPaletteRow {
                    label: format_command_label(cmd),
                    action: LinuxPaletteAction::Command(cmd.id),
                },
            ));
        }
        order += 1;
    }

    for recent in recent_files {
        let clean = sanitize_recent_path(recent);
        if clean.is_empty() {
            continue;
        }
        if let Some(best) = score_recent_entry(trimmed, &q_lower, &clean) {
            scored.push((
                best,
                order,
                LinuxPaletteRow {
                    label: format_recent_label(&clean),
                    action: LinuxPaletteAction::OpenRecent(clean),
                },
            ));
        }
        order += 1;
    }

    notezero::core::compact_sort_by(&mut scored, |a, b| {
        b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1))
    });
    scored.into_iter().map(|(_, _, row)| row).collect()
}

fn persist_recent_files(app: &mut LinuxApp, next: Settings) {
    app.settings = next;
    if app.benchmark_exit {
        return;
    }
    if let Some(path) = settings_io_gtk::settings_file_path() {
        let _ = settings_io_gtk::save_settings_to_path(&path, &app.settings);
    }
}

/// Records `path` (resolved to an absolute path) at the front of the Linux MRU list
/// and persists `settings.ini`.
pub(crate) fn record_recent_file(app: &mut LinuxApp, path: &str) {
    let resolved = resolve_recent_path(path);
    if resolved.is_empty() {
        return;
    }
    let mut next = app.settings.clone();
    next.add_recent(&resolved);
    if next.recent_files == app.settings.recent_files {
        return;
    }
    persist_recent_files(app, next);
}

/// Records the active tab's file path (if any) in the MRU recent-files list.
/// Marked `unsafe` because `LinuxApp::active_index` calls GTK FFI.
pub(crate) unsafe fn record_active_tab_recent(app: &mut LinuxApp) {
    if let Some(path) = app.active_index().and_then(|i| app.tabs[i].path.clone()) {
        record_recent_file(app, &path);
    }
}

/// Case-sensitively removes `path` from `settings.recent_files` (matching Linux filesystem semantics)
/// and returns `true` if any entry was removed.
fn remove_recent_from_settings(settings: &mut Settings, path: &str) -> bool {
    let target = sanitize_recent_path(path);
    let before = settings.recent_files.len();
    settings
        .recent_files
        .retain(|existing| existing != path && sanitize_recent_path(existing) != target);
    settings.recent_files.len() != before
}

/// Removes a stale/missing path from the Linux MRU recent-files list and persists `settings.ini`.
pub(crate) fn remove_recent_file(app: &mut LinuxApp, path: &str) -> bool {
    let mut next = app.settings.clone();
    if !remove_recent_from_settings(&mut next, path) {
        return false;
    }
    persist_recent_files(app, next);
    true
}

/// Clears all entries from the Linux MRU recent-files list and persists `settings.ini`.
pub(crate) unsafe fn clear_recent_files(app: &mut LinuxApp) {
    if app.settings.recent_files.is_empty() {
        set_status_notice(app, "Recent files list is already empty");
        return;
    }
    let mut next = app.settings.clone();
    next.recent_files.clear();
    persist_recent_files(app, next);
    set_status_notice(app, "Cleared recent files list");
}

/// Opens a recent file from the Command Palette, pruning only missing/non-file entries while
/// preserving entries that hit transient permission/I/O errors.
pub(crate) unsafe fn open_recent_file(app: &mut LinuxApp, path: &str) {
    let clean = sanitize_recent_path(path);
    if clean.is_empty() {
        return;
    }
    match std::fs::metadata(&clean) {
        Ok(meta) if meta.is_file() => app.open_path(&clean),
        Ok(_) => {
            remove_recent_file(app, &clean);
            set_status_notice(
                app,
                &format!("Recent path is not a file (removed): {clean}"),
            );
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            remove_recent_file(app, &clean);
            set_status_notice(app, &format!("Recent file not found (removed): {clean}"));
        }
        Err(err) => {
            set_status_notice(app, &format!("Cannot access recent file ({err}): {clean}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn linux_recent_files_mru_and_palette_filter() {
        // 1. Formatting strips CR/LF/NUL, preserves valid spaces & UTF-8, rejects blank-only input.
        assert_eq!(
            format_recent_label("/home/user/docs/notes.md\n\0"),
            "Recent: notes.md  —  /home/user/docs/notes.md"
        );
        assert_eq!(
            format_recent_label("/tmp/my café/ leading .md"),
            "Recent:  leading .md  —  /tmp/my café/ leading .md"
        );
        assert_eq!(format_recent_label("readme.txt"), "Recent: readme.txt");
        assert_eq!(format_recent_label("   \r\n\0 "), "");

        // 2. Empty recent_files fast path matches command-only filtering and formats shortcuts.
        let empty_all = filter_palette_actions("", &[]);
        assert_eq!(empty_all.len(), LINUX_PALETTE_COMMANDS.len());
        assert!(empty_all.iter().any(|r| r.label.contains("[Ctrl+N]")));
        let empty_filtered = filter_palette_actions("clear recent", &[]);
        assert_eq!(
            empty_filtered.first().map(|r| &r.action),
            Some(&LinuxPaletteAction::Command(
                LinuxCommandId::ClearRecentFiles
            ))
        );

        // 3. Empty query with recents appends MRU entries after commands and skips blank entries.
        let recents = vec![
            "".to_owned(),
            "   \r\n".to_owned(),
            "/tmp/alpha_notes.md".to_owned(),
            "/tmp/beta plan café.rs".to_owned(),
        ];
        let all = filter_palette_actions("", &recents);
        assert_eq!(all.len(), LINUX_PALETTE_COMMANDS.len() + 2);
        assert_eq!(
            all[all.len() - 2].action,
            LinuxPaletteAction::OpenRecent("/tmp/alpha_notes.md".to_owned())
        );
        assert_eq!(
            all[all.len() - 1].label,
            "Recent: beta plan café.rs  —  /tmp/beta plan café.rs"
        );

        // 4. Fuzzy query matches recent files, ranks `Clear Recent Files` on "recent" (no prefix hijack),
        // and returns empty on non-matching queries.
        let by_file = filter_palette_actions("alpha_notes", &recents);
        assert_eq!(
            by_file.first().map(|r| &r.action),
            Some(&LinuxPaletteAction::OpenRecent(
                "/tmp/alpha_notes.md".to_owned()
            ))
        );
        let by_recent_word = filter_palette_actions("recent", &recents);
        assert_eq!(
            by_recent_word.first().map(|r| &r.action),
            Some(&LinuxPaletteAction::Command(
                LinuxCommandId::ClearRecentFiles
            ))
        );
        assert!(filter_palette_actions("zzzz_no_match", &recents).is_empty());

        // 5. Relative path resolution converts relative inputs to absolute paths.
        let resolved_rel = resolve_recent_path("Cargo.toml");
        assert!(Path::new(&resolved_rel).is_absolute());
        assert!(resolved_rel.ends_with("Cargo.toml"));

        // 6. MRU ordering, eviction past MAX_RECENT_FILES (10), dedup promotion, and case-sensitive removal.
        let mut settings = settings_io_gtk::linux_default_settings();
        for i in 0..12 {
            settings.add_recent(&format!("/tmp/file_{i}.md"));
        }
        let expected_desc: Vec<String> =
            (2..12).rev().map(|i| format!("/tmp/file_{i}.md")).collect();
        assert_eq!(settings.recent_files, expected_desc);
        assert!(!settings.recent_files.contains(&"/tmp/file_0.md".to_owned()));
        assert!(!settings.recent_files.contains(&"/tmp/file_1.md".to_owned()));

        settings.add_recent("/tmp/file_5.md");
        assert_eq!(settings.recent_files[0], "/tmp/file_5.md");
        assert_eq!(settings.recent_files[1], "/tmp/file_11.md");
        assert_eq!(
            settings
                .recent_files
                .iter()
                .filter(|p| p.as_str() == "/tmp/file_5.md")
                .count(),
            1
        );

        // Case-sensitive Linux removal: removing `/tmp/Notes.md` must NOT drop `/tmp/notes.md`.
        let mut cs_settings = settings_io_gtk::linux_default_settings();
        cs_settings.recent_files = vec!["/tmp/Notes.md".to_owned(), "/tmp/notes.md".to_owned()];
        assert!(remove_recent_from_settings(
            &mut cs_settings,
            "/tmp/Notes.md"
        ));
        assert_eq!(cs_settings.recent_files, vec!["/tmp/notes.md".to_owned()]);
        assert!(!remove_recent_from_settings(
            &mut cs_settings,
            "/tmp/missing.md"
        ));

        // 7. Panic-safe temp-dir INI round-trip (including UTF-8 and spaces).
        settings.add_recent("/tmp/my café/doc with spaces.md");
        let pid = std::process::id();
        let guard = TempDirGuard(
            std::env::temp_dir().join(format!("notezero_recent_files_rule101_test_{pid}")),
        );
        let _ = std::fs::remove_dir_all(&guard.0);
        let ini_path = guard.0.join("settings.ini");
        settings_io_gtk::save_settings_to_path(&ini_path, &settings).expect("save recent ini");
        let reloaded = settings_io_gtk::load_settings_from_path(&ini_path);
        assert_eq!(reloaded.recent_files, settings.recent_files);
    }
}
