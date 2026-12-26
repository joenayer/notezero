//! Linux GTK 3 Typora-style Markdown table authoring operations for Command Palette parity.
//!
//! Wires `core::md_table_edit` (`insert_markdown_table`, `format_markdown_table`,
//! `table_cycle_col_align`, `table_add_row_below`, `table_add_col_right`) into the GTK 3
//! editor with UTF-8 <-> GTK char-offset mapping, read-only & 256 KiB size guards, fold
//! safety, atomic undo snapshots, selection restoration, and full UI/badge refresh
//! (`0 B` Win64 PE delta).

use std::ffi::c_int;

use notezero::core::code_assist::clamp_char_boundary;
use notezero::core::md_table_edit::{
    format_markdown_table, insert_markdown_table, table_add_col_right, table_add_row_below,
    table_cycle_col_align, TableEdit, MAX_TABLE_EDIT_BYTES,
};

use crate::linux::gtk_ffi::{GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::text_ops_gtk::{byte_offset_to_char, char_offset_to_byte};
use crate::linux::{
    focus_and_goto_gtk, fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp,
};

/// Supported Linux GTK 3 Markdown table authoring operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkdownTableOp {
    Insert3x2,
    FormatTable,
    CycleColAlign,
    AddRowBelow,
    AddColRight,
}

/// Typed reason why `plan_markdown_table_op` skipped an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableOpSkipReason {
    NotInTable,
    ExceedsLimit,
}

impl TableOpSkipReason {
    pub(crate) fn status_notice(self) -> &'static str {
        match self {
            Self::NotInTable => "Cursor is not inside a Markdown table.",
            Self::ExceedsLimit => {
                "File exceeds 256 KiB Markdown table limit — skipped to protect latency."
            }
        }
    }
}

impl MarkdownTableOp {
    pub(crate) fn status_label(self) -> &'static str {
        match self {
            Self::Insert3x2 => "Inserted 3x2 Markdown table",
            Self::FormatTable => "Formatted Markdown table",
            Self::CycleColAlign => "Cycled Markdown table column alignment",
            Self::AddRowBelow => "Added Markdown table row below",
            Self::AddColRight => "Added Markdown table column right",
        }
    }

    pub(crate) fn unchanged_notice(self) -> &'static str {
        match self {
            Self::FormatTable => "Table is already formatted.",
            Self::Insert3x2 | Self::CycleColAlign | Self::AddRowBelow | Self::AddColRight => {
                "No changes."
            }
        }
    }
}

/// Pure result of planning a Markdown table operation using GTK Unicode scalar (`char`) offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxTableOpPlan {
    pub(crate) text: String,
    pub(crate) sel_start_char: usize,
    pub(crate) sel_end_char: usize,
    pub(crate) changed: bool,
}

/// Plans `op` against `text` at GTK char offset `caret_char`, returning a typed skip reason
/// when the input/output exceeds `MAX_TABLE_EDIT_BYTES` or the cursor is outside a table.
pub(crate) fn plan_markdown_table_op(
    text: &str,
    caret_char: usize,
    op: MarkdownTableOp,
) -> Result<LinuxTableOpPlan, TableOpSkipReason> {
    if text.len() > MAX_TABLE_EDIT_BYTES {
        return Err(TableOpSkipReason::ExceedsLimit);
    }
    let caret_byte = char_offset_to_byte(text, caret_char);
    let edit: TableEdit = match op {
        MarkdownTableOp::Insert3x2 => {
            let (md, sel_s, sel_e) = insert_markdown_table(3, 2);
            let pfx = if caret_byte > 0 && !text[..caret_byte].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            TableEdit {
                replace_start: caret_byte,
                replace_end: caret_byte,
                replacement: format!("{pfx}{md}\n"),
                select_start: caret_byte + pfx.len() + sel_s,
                select_end: caret_byte + pfx.len() + sel_e,
            }
        }
        MarkdownTableOp::FormatTable => {
            format_markdown_table(text, caret_byte).ok_or(TableOpSkipReason::NotInTable)?
        }
        MarkdownTableOp::CycleColAlign => {
            table_cycle_col_align(text, caret_byte).ok_or(TableOpSkipReason::NotInTable)?
        }
        MarkdownTableOp::AddRowBelow => {
            table_add_row_below(text, caret_byte).ok_or(TableOpSkipReason::NotInTable)?
        }
        MarkdownTableOp::AddColRight => {
            table_add_col_right(text, caret_byte).ok_or(TableOpSkipReason::NotInTable)?
        }
    };

    let rs = clamp_char_boundary(text, edit.replace_start);
    let re = clamp_char_boundary(text, edit.replace_end);
    let (rs, re) = (rs.min(re), rs.max(re));
    let new_len = text
        .len()
        .saturating_sub(re - rs)
        .saturating_add(edit.replacement.len());
    if new_len > MAX_TABLE_EDIT_BYTES {
        return Err(TableOpSkipReason::ExceedsLimit);
    }
    let mut updated = String::with_capacity(new_len);
    updated.push_str(&text[..rs]);
    updated.push_str(&edit.replacement);
    updated.push_str(&text[re..]);

    let changed = updated != text;
    let sel_start_char = byte_offset_to_char(&updated, edit.select_start);
    let sel_end_char = byte_offset_to_char(&updated, edit.select_end);
    Ok(LinuxTableOpPlan {
        text: updated,
        sel_start_char,
        sel_end_char,
        changed,
    })
}

/// Executes `op` on the active Linux GTK 3 tab with read-only, fold, undo, and badge safety.
pub(crate) unsafe fn run_table_op_active(app: &mut LinuxApp, op: MarkdownTableOp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    if !app.tabs[idx].fold.collapsed_lines().is_empty() {
        fold_gutter_gtk::unfold_all_active(app);
        set_status_notice(
            app,
            "Unfolded collapsed regions — repeat command to apply table edit.",
        );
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

    let char_count = (app.gtk.gtk_text_buffer_get_char_count)(src_buf).max(0) as usize;
    if app.tabs[idx].full_text.len() > MAX_TABLE_EDIT_BYTES || char_count > MAX_TABLE_EDIT_BYTES {
        set_status_notice(app, TableOpSkipReason::ExceedsLimit.status_notice());
        return;
    }

    let old_text = app.gtk.read_buffer(src_buf);
    if old_text.len() > MAX_TABLE_EDIT_BYTES {
        set_status_notice(app, TableOpSkipReason::ExceedsLimit.status_notice());
        return;
    }

    let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
    let mut cur_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut cur_it, mark);
    let caret_char = (app.gtk.gtk_text_iter_get_offset)(&cur_it).max(0) as usize;

    let plan = match plan_markdown_table_op(&old_text, caret_char, op) {
        Ok(plan) => plan,
        Err(reason) => {
            set_status_notice(app, reason.status_notice());
            return;
        }
    };

    if !plan.changed {
        set_status_notice(app, op.unchanged_notice());
        return;
    }

    {
        let _suppress = SuppressChangeGuard::enter();
        app.gtk.write_buffer(src_buf, &plan.text);
    }
    record_undo_transition(&mut app.tabs[idx], &old_text, &plan.text);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.tabs[idx].full_text = plan.text;

    let mut bound_it = GtkTextIter::zeroed();
    let mut ins_it = GtkTextIter::zeroed();
    let start_off = plan.sel_start_char.min(c_int::MAX as usize) as c_int;
    let end_off = plan.sel_end_char.min(c_int::MAX as usize) as c_int;
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut bound_it, start_off);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut ins_it, end_off);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &mut ins_it, &mut bound_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut ins_it, 0.1, 0, 0.0, 0.0);

    app.last_find_char_offset = None;
    source_highlight::refresh_tab_syntax(app, idx);
    focus_and_goto_gtk::sync_focus_and_typewriter(app, idx);
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
    search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    session_io::mark_session_dirty(app);
    set_status_notice(app, op.status_label());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_table_ops_insert_format_align_add_row_and_col_parity() {
        // 1. Insert 3x2 table after UTF-8 prefix selects "Header 1" using GTK char offsets.
        let prefix = "Café 🚀";
        let ins =
            plan_markdown_table_op(prefix, prefix.chars().count(), MarkdownTableOp::Insert3x2);
        assert!(ins.is_ok());
        if let Ok(plan) = ins {
            assert!(plan.changed);
            assert!(plan
                .text
                .starts_with("Café 🚀\n| Header 1 | Header 2 | Header 3 |"));
            let selected: String = plan
                .text
                .chars()
                .skip(plan.sel_start_char)
                .take(plan.sel_end_char.saturating_sub(plan.sel_start_char))
                .collect();
            assert_eq!(selected, "Header 1");
        }

        // 2. Format misaligned UTF-8 table at cursor preserves valid GTK char selection bounds.
        let messy = "| Café | 🚀 |\n|---|---|\n| 1234 | 5 |\n";
        let fmt = plan_markdown_table_op(messy, 2, MarkdownTableOp::FormatTable);
        assert!(fmt.is_ok());
        if let Ok(plan) = fmt {
            assert!(plan.changed);
            assert!(plan.text.contains("| Café |"));
            assert!(plan.text.contains("🚀"));
            assert!(plan.text.contains("| 1234 |"));
            assert!(plan.sel_start_char <= plan.sel_end_char);
            assert!(plan.sel_end_char <= plan.text.chars().count());
        }

        // 3. Cycle column alignment (Left -> Center -> Right -> Left).
        let aligned = "| A   | B   |\n| --- | --- |\n| 1   | 2   |\n";
        let c1 = plan_markdown_table_op(aligned, 2, MarkdownTableOp::CycleColAlign);
        assert!(c1
            .as_ref()
            .is_ok_and(|p| p.changed && p.text.contains("| :-: |")));
        let c2 = c1
            .as_ref()
            .ok()
            .and_then(|p| plan_markdown_table_op(&p.text, 2, MarkdownTableOp::CycleColAlign).ok());
        assert!(c2
            .as_ref()
            .is_some_and(|p| p.changed && p.text.contains("| --: |")));
        let c3 = c2
            .as_ref()
            .and_then(|p| plan_markdown_table_op(&p.text, 2, MarkdownTableOp::CycleColAlign).ok());
        assert!(c3
            .as_ref()
            .is_some_and(|p| p.changed && p.text.contains("| --- |")));

        // 4. Add row below increases row count by 1.
        let row_added = plan_markdown_table_op(aligned, 2, MarkdownTableOp::AddRowBelow);
        assert!(row_added.is_ok());
        if let Ok(plan) = row_added {
            assert!(plan.changed);
            assert_eq!(plan.text.lines().count(), aligned.lines().count() + 1);
            assert!(plan.sel_end_char <= plan.text.chars().count());
        }

        // 5. Add column right appends a 3rd column to header, separator, and body.
        let col_added = plan_markdown_table_op(aligned, 2, MarkdownTableOp::AddColRight);
        assert!(col_added.is_ok());
        if let Ok(plan) = col_added {
            assert!(plan.changed);
            for line in plan.text.lines() {
                assert_eq!(
                    line.matches('|').count(),
                    4,
                    "expected 3-col pipe row: {line}"
                );
            }
            assert!(plan.sel_end_char <= plan.text.chars().count());
        }

        // 6. Non-table cursor returns NotInTable; oversized input OR output returns ExceedsLimit.
        assert_eq!(
            plan_markdown_table_op("plain prose only\n", 5, MarkdownTableOp::FormatTable),
            Err(TableOpSkipReason::NotInTable)
        );
        assert_eq!(
            plan_markdown_table_op("plain prose only\n", 5, MarkdownTableOp::AddRowBelow),
            Err(TableOpSkipReason::NotInTable)
        );
        let huge = "x".repeat(MAX_TABLE_EDIT_BYTES + 1);
        assert_eq!(
            plan_markdown_table_op(&huge, 0, MarkdownTableOp::Insert3x2),
            Err(TableOpSkipReason::ExceedsLimit)
        );
        let near_limit = format!(
            "{aligned}{}",
            "x".repeat(MAX_TABLE_EDIT_BYTES - aligned.len())
        );
        assert_eq!(
            plan_markdown_table_op(&near_limit, 2, MarkdownTableOp::AddRowBelow),
            Err(TableOpSkipReason::ExceedsLimit)
        );
    }
}
