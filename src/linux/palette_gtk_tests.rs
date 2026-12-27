use super::*;

#[test]
fn palette_empty_query_returns_all_unique_commands() {
    let all = filter_linux_palette_commands("");
    let ws = filter_linux_palette_commands("   ");
    assert_eq!(all.len(), LINUX_PALETTE_COMMANDS.len());
    assert_eq!(ws.len(), all.len());
    assert!(all.len() >= 15);
    for (i, a) in all.iter().enumerate() {
        assert!(!a.label.is_empty());
        for b in all.iter().skip(i + 1) {
            assert_ne!(a.id, b.id, "duplicate LinuxCommandId in palette");
            assert_ne!(a.label, b.label, "duplicate label in palette: {}", a.label);
        }
    }
    let ids: Vec<LinuxCommandId> = all.iter().map(|c| c.id).collect();
    for required in [
        LinuxCommandId::ReloadFromDisk,
        LinuxCommandId::ToggleSplitCompare,
        LinuxCommandId::ToggleCloneView,
        LinuxCommandId::NextDiffHunk,
        LinuxCommandId::PrevDiffHunk,
        LinuxCommandId::MacroToggleRecord,
        LinuxCommandId::MacroPlayback,
        LinuxCommandId::MacroSave,
        LinuxCommandId::MacroLoad,
        LinuxCommandId::SpellcheckDocument,
        LinuxCommandId::ToggleSpellcheck,
        LinuxCommandId::WorkspaceToggle,
        LinuxCommandId::WorkspaceOpenFolder,
        LinuxCommandId::WorkspaceRefresh,
        LinuxCommandId::WorkspaceQuickOpen,
        LinuxCommandId::ToggleSecretShield,
        LinuxCommandId::CopyRedacted,
        LinuxCommandId::ToggleSyncScroll,
        LinuxCommandId::ClearRecentFiles,
        LinuxCommandId::CleanAiOutput,
        LinuxCommandId::PasteClean,
        LinuxCommandId::InsertTimeDate,
        LinuxCommandId::SaveAll,
        LinuxCommandId::FoldAll,
        LinuxCommandId::InvertBookmarks,
        LinuxCommandId::CopyBookmarkedLines,
        LinuxCommandId::CutBookmarkedLines,
        LinuxCommandId::DeleteBookmarkedLines,
        LinuxCommandId::DeleteUnbookmarkedLines,
        LinuxCommandId::SortLinesDesc,
        LinuxCommandId::ConvertUppercase,
        LinuxCommandId::ConvertLowercase,
        LinuxCommandId::ConvertTitleCase,
        LinuxCommandId::MdInsertTable,
        LinuxCommandId::MdFormatTable,
        LinuxCommandId::MdCycleTableAlign,
        LinuxCommandId::MdAddTableRow,
        LinuxCommandId::MdAddTableCol,
        LinuxCommandId::ZoomIn,
        LinuxCommandId::ZoomOut,
        LinuxCommandId::ZoomReset,
        LinuxCommandId::DuplicateLine,
        LinuxCommandId::MoveLinesUp,
        LinuxCommandId::MoveLinesDown,
        LinuxCommandId::MdBold,
        LinuxCommandId::MdItalic,
        LinuxCommandId::MdStrikethrough,
        LinuxCommandId::MdInlineCode,
        LinuxCommandId::OpenFile,
        LinuxCommandId::SaveFile,
        LinuxCommandId::CloseTab,
        LinuxCommandId::Undo,
        LinuxCommandId::Redo,
        LinuxCommandId::FindInTab,
        LinuxCommandId::ReplaceInTab,
        LinuxCommandId::SelectAllOccurrences,
        LinuxCommandId::JumpToMatchingBracket,
        LinuxCommandId::SelectToMatchingBracket,
        LinuxCommandId::ToggleTaskCheckbox,
        LinuxCommandId::CompareAgainstDisk,
        LinuxCommandId::CopyRenderedHtml,
        LinuxCommandId::ThemeDark,
        LinuxCommandId::ThemeLight,
        LinuxCommandId::ThemePaper,
        LinuxCommandId::ViewReaderMode,
        LinuxCommandId::ViewSplitMode,
        LinuxCommandId::ViewSourceMode,
        LinuxCommandId::SetEncodingUtf8,
        LinuxCommandId::SetEncodingUtf8Bom,
        LinuxCommandId::SetEncodingUtf16Le,
        LinuxCommandId::SetEncodingUtf16Be,
        LinuxCommandId::SetEncodingAnsi,
        LinuxCommandId::SetLineEndingLf,
        LinuxCommandId::SetLineEndingCrlf,
        LinuxCommandId::SetLineEndingCr,
        LinuxCommandId::HelpAbout,
        LinuxCommandId::FindNext,
        LinuxCommandId::FindPrev,
        LinuxCommandId::MultiCursorAddBelow,
        LinuxCommandId::MultiCursorAddAbove,
        LinuxCommandId::MultiCursorClear,
        LinuxCommandId::ExitSplitCompare,
        LinuxCommandId::MultiCursorColRight,
        LinuxCommandId::MultiCursorColLeft,
        LinuxCommandId::MultiCursorCopyColumn,
        LinuxCommandId::MultiCursorPasteColumn,
        LinuxCommandId::ThemeSystem,
        LinuxCommandId::ExitApp,
        LinuxCommandId::EditCut,
        LinuxCommandId::EditCopy,
        LinuxCommandId::EditPaste,
        LinuxCommandId::EditDelete,
        LinuxCommandId::OpenSettings,
        LinuxCommandId::EditFont,
        LinuxCommandId::AccentSystem,
        LinuxCommandId::AccentPreset,
    ] {
        assert!(ids.contains(&required), "missing {required:?} in palette");
    }
}

#[test]
fn palette_fuzzy_filter_ranks_outline_bookmark_encoding_and_eol() {
    for (q, expected) in [
        ("outline", C::ToggleOutline),
        ("OUTLINE", C::ToggleOutline),
        ("Encoding", C::CycleEncoding),
        ("eol", C::CycleLineEnding),
        ("clear bookmark", C::ClearBookmarks),
        ("next bookmark", C::NextBookmark),
        ("prev bookmark", C::PrevBookmark),
        ("invert bookmark", C::InvertBookmarks),
        ("copy bookmarked", C::CopyBookmarkedLines),
        ("cut bookmarked", C::CutBookmarkedLines),
        ("remove bookmarked", C::DeleteBookmarkedLines),
        ("remove unmarked", C::DeleteUnbookmarkedLines),
        ("reload", C::ReloadFromDisk),
        ("split-view", C::ToggleSplitCompare),
        ("clone", C::ToggleCloneView),
        ("record", C::MacroToggleRecord),
        ("playback", C::MacroPlayback),
        ("save macro", C::MacroSave),
        ("load macro", C::MacroLoad),
        ("spellcheck", C::SpellcheckDocument),
        ("workspace tree", C::WorkspaceToggle),
        ("quick open", C::WorkspaceQuickOpen),
        ("secret shield", C::ToggleSecretShield),
        ("copy redacted", C::CopyRedacted),
        ("sync scroll", C::ToggleSyncScroll),
        ("clear recent", C::ClearRecentFiles),
        ("clean ai", C::CleanAiOutput),
        ("paste clean", C::PasteClean),
        ("time/date", C::InsertTimeDate),
        ("save all", C::SaveAll),
        ("fold all", C::FoldAll),
        ("sort lines descending", C::SortLinesDesc),
        ("uppercase", C::ConvertUppercase),
        ("lowercase", C::ConvertLowercase),
        ("title case", C::ConvertTitleCase),
        ("insert 3x2 table", C::MdInsertTable),
        ("format table", C::MdFormatTable),
        ("cycle table column", C::MdCycleTableAlign),
        ("add table row", C::MdAddTableRow),
        ("add table column", C::MdAddTableCol),
    ] {
        assert_eq!(
            filter_linux_palette_commands(q).first().map(|c| c.id),
            Some(expected),
            "query {q:?}"
        );
    }
    assert!(filter_linux_palette_commands("zzzzzz_no_match").is_empty());
}

#[test]
fn palette_rule_110_zoom_line_and_markdown_format_parity() {
    for (q, expected, shortcut) in [
        ("zoom in", C::ZoomIn, "Ctrl++"),
        ("zoom out", C::ZoomOut, "Ctrl+-"),
        ("reset zoom", C::ZoomReset, "Ctrl+0"),
        ("100%", C::ZoomReset, "Ctrl+0"),
        ("duplicate line", C::DuplicateLine, "Ctrl+Shift+D"),
        ("remove duplicate", C::DedupeLines, ""),
        ("move line up", C::MoveLinesUp, "Alt+Up"),
        ("move line down", C::MoveLinesDown, "Alt+Down"),
        ("toggle bold", C::MdBold, "Ctrl+Shift+B"),
        ("bold", C::MdBold, "Ctrl+Shift+B"),
        ("toggle italic", C::MdItalic, "Ctrl+I"),
        ("italic", C::MdItalic, "Ctrl+I"),
        ("strikethrough", C::MdStrikethrough, "Ctrl+Shift+X"),
        ("strike", C::MdStrikethrough, "Ctrl+Shift+X"),
        ("inline code", C::MdInlineCode, "Ctrl+`"),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
    // Verify zero non-empty shortcut collisions across the entire Linux Command Palette.
    for (i, a) in LINUX_PALETTE_COMMANDS.iter().enumerate() {
        if a.shortcut.is_empty() {
            continue;
        }
        for b in LINUX_PALETTE_COMMANDS.iter().skip(i + 1) {
            assert_ne!(
                a.shortcut, b.shortcut,
                "shortcut collision {:?} between {:?} and {:?}",
                a.shortcut, a.id, b.id
            );
        }
    }
}

#[test]
fn palette_rule_111_core_file_edit_find_view_multicursor_parity() {
    for (q, expected, shortcut) in [
        ("open file", C::OpenFile, "Ctrl+O"),
        ("save active tab", C::SaveFile, "Ctrl+S"),
        ("close active tab", C::CloseTab, "Ctrl+W"),
        ("undo", C::Undo, "Ctrl+Z"),
        ("redo", C::Redo, "Ctrl+Y"),
        ("find in active tab", C::FindInTab, "Ctrl+F"),
        ("find and replace", C::ReplaceInTab, "Ctrl+H"),
        ("select all occurrences", C::SelectAllOccurrences, "Alt+F3"),
        ("reader mode", C::ViewReaderMode, "Ctrl+1"),
        ("split mode", C::ViewSplitMode, "Ctrl+2"),
        ("source mode", C::ViewSourceMode, "Ctrl+3"),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_112_bracket_and_task_checkbox_parity() {
    for (q, expected, shortcut) in [
        (
            "go to matching bracket",
            C::JumpToMatchingBracket,
            "Ctrl+Shift+M",
        ),
        ("matching bracket", C::JumpToMatchingBracket, "Ctrl+Shift+M"),
        (
            "select to matching bracket",
            C::SelectToMatchingBracket,
            "Ctrl+Shift+Alt+M",
        ),
        (
            "toggle task checkbox",
            C::ToggleTaskCheckbox,
            "Ctrl+Shift+Enter",
        ),
        ("task checkbox", C::ToggleTaskCheckbox, "Ctrl+Shift+Enter"),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_113_disk_diff_html_and_theme_parity() {
    for (q, expected) in [
        ("compare active tab against disk", C::CompareAgainstDisk),
        ("against disk", C::CompareAgainstDisk),
        ("copy rendered html", C::CopyRenderedHtml),
        ("copy html", C::CopyRenderedHtml),
        ("set dark theme", C::ThemeDark),
        ("dark theme", C::ThemeDark),
        ("set light theme", C::ThemeLight),
        ("light theme", C::ThemeLight),
        ("set paper theme", C::ThemePaper),
        ("paper theme", C::ThemePaper),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
    }
}

#[test]
fn palette_rule_114_zero_prompt_session_parity() {
    for q in [
        "toggle zero prompt session exit",
        "zero prompt session",
        "zero prompt",
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(
            top.map(|c| c.id),
            Some(C::ToggleZeroPromptSession),
            "query {q:?}"
        );
    }
}

#[test]
fn palette_rule_115_view_chrome_and_nav_parity() {
    for (q, expected, shortcut) in [
        ("toggle line numbers gutter", C::ToggleLineNumbers, ""),
        ("line numbers", C::ToggleLineNumbers, ""),
        ("toggle status bar", C::ToggleStatusBar, ""),
        ("status bar", C::ToggleStatusBar, ""),
        ("edit: select all", C::SelectAll, "Ctrl+A"),
        ("select all", C::SelectAll, "Ctrl+A"),
        ("next tab", C::NextTab, "Ctrl+Tab"),
        ("previous tab", C::PrevTab, "Ctrl+Shift+Tab"),
        ("open containing folder", C::OpenContainingFolder, ""),
        ("containing folder", C::OpenContainingFolder, ""),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_116_autosave_tail_window_parity() {
    for (q, expected, shortcut) in [
        ("toggle auto-save", C::ToggleAutoSave, ""),
        ("auto-save", C::ToggleAutoSave, ""),
        ("toggle follow tail", C::ToggleFollowTail, ""),
        ("follow tail", C::ToggleFollowTail, ""),
        ("file: new window", C::NewWindow, "Ctrl+Shift+N"),
        ("move active tab to new window", C::MoveTabNewWindow, ""),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_117_encoding_eol_about_parity() {
    for (q, expected) in [
        ("utf-8", C::SetEncodingUtf8),
        ("utf-8 bom", C::SetEncodingUtf8Bom),
        ("utf-16 le", C::SetEncodingUtf16Le),
        ("utf-16 be", C::SetEncodingUtf16Be),
        ("ansi", C::SetEncodingAnsi),
        ("lf", C::SetLineEndingLf),
        ("crlf", C::SetLineEndingCrlf),
        ("cr", C::SetLineEndingCr),
        ("about", C::HelpAbout),
        ("about notezero", C::HelpAbout),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(""),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_118_find_mc_compare_parity() {
    for (q, expected, shortcut) in [
        ("find next", C::FindNext, "F3"),
        ("find next f3", C::FindNext, "F3"),
        ("find previous", C::FindPrev, "Shift+F3"),
        ("find prev", C::FindPrev, "Shift+F3"),
        ("add caret below", C::MultiCursorAddBelow, "Alt+Shift+Down"),
        ("caret below", C::MultiCursorAddBelow, "Alt+Shift+Down"),
        ("add caret above", C::MultiCursorAddAbove, "Alt+Shift+Up"),
        ("caret above", C::MultiCursorAddAbove, "Alt+Shift+Up"),
        ("clear extra carets", C::MultiCursorClear, "Esc"),
        ("clear caret", C::MultiCursorClear, "Esc"),
        ("exit split compare", C::ExitSplitCompare, ""),
        ("exit compare", C::ExitSplitCompare, ""),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_119_column_theme_exit_parity() {
    for (q, expected, shortcut) in [
        (
            "extend column right",
            C::MultiCursorColRight,
            "Alt+Shift+Right",
        ),
        ("extend right", C::MultiCursorColRight, "Alt+Shift+Right"),
        (
            "extend column left",
            C::MultiCursorColLeft,
            "Alt+Shift+Left",
        ),
        ("extend left", C::MultiCursorColLeft, "Alt+Shift+Left"),
        ("copy column block", C::MultiCursorCopyColumn, "Alt+Shift+C"),
        ("copy column", C::MultiCursorCopyColumn, "Alt+Shift+C"),
        (
            "paste column block",
            C::MultiCursorPasteColumn,
            "Alt+Shift+V",
        ),
        ("paste column", C::MultiCursorPasteColumn, "Alt+Shift+V"),
        ("set system theme", C::ThemeSystem, ""),
        ("system theme", C::ThemeSystem, ""),
        ("file: exit notezero", C::ExitApp, "Ctrl+Q"),
        ("exit notezero", C::ExitApp, "Ctrl+Q"),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
}

#[test]
fn palette_rule_120_edit_clipboard_settings_parity() {
    for (q, expected, shortcut) in [
        ("cut", C::EditCut, "Ctrl+X"),
        ("cut selection", C::EditCut, "Ctrl+X"),
        ("edit: cut", C::EditCut, "Ctrl+X"),
        ("copy selection", C::EditCopy, "Ctrl+C"),
        ("edit: copy selection", C::EditCopy, "Ctrl+C"),
        ("edit: paste", C::EditPaste, "Ctrl+V"),
        ("delete", C::EditDelete, "Del"),
        ("delete selection", C::EditDelete, "Del"),
        ("open settings", C::OpenSettings, ""),
        ("open settings file", C::OpenSettings, ""),
        ("settings.ini", C::OpenSettings, ""),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
    // Single-word competitive queries ("copy", "paste", "settings") must surface the
    // Rule 120 commands among matching candidates even when earlier/prefix entries exist.
    for (q, must_include) in [
        ("copy", C::EditCopy),
        ("paste", C::EditPaste),
        ("settings", C::OpenSettings),
    ] {
        let ids: Vec<C> = filter_linux_palette_commands(q)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(
            ids.contains(&must_include),
            "query {q:?} missing {must_include:?}"
        );
    }
}

#[test]
fn palette_rule_122_font_and_accent_parity() {
    for (q, expected, shortcut) in [
        ("font", C::EditFont, ""),
        ("edit: font", C::EditFont, ""),
        ("accent system", C::AccentSystem, ""),
        ("accent — system", C::AccentSystem, ""),
        ("accent preset", C::AccentPreset, ""),
        ("accent — preset", C::AccentPreset, ""),
    ] {
        let top = filter_linux_palette_commands(q).first().copied();
        assert_eq!(top.map(|c| c.id), Some(expected), "query {q:?}");
        assert_eq!(
            top.map(|c| c.shortcut),
            Some(shortcut),
            "shortcut mismatch for {expected:?}"
        );
    }
    let accent_ids: Vec<C> = filter_linux_palette_commands("accent")
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert!(accent_ids.contains(&C::AccentSystem));
    assert!(accent_ids.contains(&C::AccentPreset));
    for (q, must_include) in [("os theme", C::AccentSystem), ("notezero", C::AccentPreset)] {
        let ids: Vec<C> = filter_linux_palette_commands(q)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert!(
            ids.contains(&must_include),
            "query {q:?} missing {must_include:?}"
        );
    }
}
