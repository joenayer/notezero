//! Linux GTK 3 Workspace Tree Sidebar (`Ctrl+B`), Open Folder & Refresh backed by `WorkspaceTree`.
//!
//! Pure-Rust dynamic GTK 3 FFI reusing `notezero::core::workspace::WorkspaceTree` with zero
//! extra crate dependencies and 0 B Win64 PE delta.

use std::path::{Path, PathBuf};

use notezero::core::workspace::{WorkspaceRow, WorkspaceTree};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER,
    GTK_ORIENTATION_HORIZONTAL, GTK_ORIENTATION_VERTICAL,
};
pub(crate) use crate::linux::quick_open_gtk::{close_quick_open_if_open, open_quick_open_dialog};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::LinuxApp;

pub(crate) const MAX_ROW_NAME_CHARS: usize = 48;
const MAX_VISIBLE_TREE_ROWS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RowAction {
    ToggledDir(String),
    OpenFile(PathBuf),
}

pub(crate) struct WorkspaceSidebar {
    pub(crate) container: GtkWidget,
    pub(crate) header_label: GtkWidget,
    pub(crate) list_box: GtkWidget,
    pub(crate) buttons: [GtkWidget; 4],
    pub(crate) quick_open_state: GPointer,
    pub(crate) visible: bool,
    pub(crate) tree: WorkspaceTree,
}

/// Formats the sidebar header showing the active root folder name and file count.
pub(crate) fn format_workspace_header(tree: &WorkspaceTree) -> String {
    if tree.is_empty() {
        "Files (No Folder)".to_owned()
    } else {
        let plus = if tree.is_truncated() { "+" } else { "" };
        format!(
            "Files · {} ({}{plus})",
            tree.root_name(),
            tree.total_files()
        )
    }
}

/// Formats a single workspace row with depth indentation, folder chevron, and UTF-8 safe cap.
pub(crate) fn format_workspace_row(row: &WorkspaceRow) -> String {
    let indent = "  ".repeat(row.depth.min(6));
    let prefix = match (row.is_dir, row.expanded) {
        (true, true) => "▾ ",
        (true, false) => "▸ ",
        (false, _) => "  ",
    };
    format!(
        "{indent}{prefix}{}",
        truncate_utf8(&row.name, MAX_ROW_NAME_CHARS)
    )
}

/// Formats a concise status-bar notice after loading or refreshing a workspace folder.
pub(crate) fn format_workspace_status(tree: &WorkspaceTree) -> String {
    if tree.is_empty() {
        "Workspace: no folder open".to_owned()
    } else {
        let trunc = if tree.is_truncated() { " (capped)" } else { "" };
        format!(
            "Workspace: {} ({} files{trunc})",
            tree.root_name(),
            tree.total_files()
        )
    }
}

/// Re-scans the active workspace root while preserving currently expanded directory paths.
pub(crate) fn rescan_preserving_expanded(tree: &mut WorkspaceTree) -> bool {
    let Some(root) = tree.root().map(Path::to_path_buf) else {
        return false;
    };
    let prev: Vec<String> = tree
        .visible_rows()
        .into_iter()
        .filter(|r| r.is_dir && r.expanded)
        .map(|r| r.rel_path)
        .collect();
    let mut fresh = WorkspaceTree::scan(&root);
    for rel in prev {
        if fresh
            .entries()
            .iter()
            .any(|e| e.is_dir && e.rel_path == rel)
        {
            fresh.toggle_dir(&rel);
        }
    }
    *tree = fresh;
    true
}

/// Resolves clicking/activating visible row `row_idx`: toggles a folder or returns a file path.
pub(crate) fn resolve_row_activation(
    tree: &mut WorkspaceTree,
    row_idx: usize,
) -> Option<RowAction> {
    let rows = tree.visible_rows();
    let row = rows.get(row_idx)?;
    if row.is_dir {
        let rel = row.rel_path.clone();
        tree.toggle_dir(&rel);
        Some(RowAction::ToggledDir(rel))
    } else {
        Some(RowAction::OpenFile(row.full_path.clone()))
    }
}

pub(crate) fn truncate_utf8(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub(crate) unsafe extern "C" fn destroy_child_widget(child: GtkWidget, gtk_ptr: GPointer) {
    if !child.is_null() && !gtk_ptr.is_null() {
        ((*(gtk_ptr as *const GtkLib)).gtk_widget_destroy)(child);
    }
}

pub(crate) unsafe fn insert_list_label(gtk: &GtkLib, list_box: GtkWidget, text: &str) {
    let lbl = (gtk.gtk_label_new)(cstr(text).as_ptr());
    (gtk.gtk_label_set_xalign)(lbl, 0.0);
    (gtk.gtk_list_box_insert)(list_box, lbl, -1);
}

/// Builds the collapsible Workspace Tree sidebar and packs `[workspace | notebook]` into a paned.
pub(crate) unsafe fn build_workspace_sidebar(
    gtk: &GtkLib,
    header: GtkWidget,
    notebook: GtkWidget,
) -> (WorkspaceSidebar, GtkWidget) {
    let toggle_btn = (gtk.gtk_button_new_with_label)(cstr("Files").as_ptr());
    (gtk.gtk_widget_set_tooltip_text)(toggle_btn, cstr("Toggle Workspace Tree (Ctrl+B)").as_ptr());
    gtk.set_accessible_name(toggle_btn, "Workspace Tree Sidebar");
    (gtk.gtk_header_bar_pack_end)(header, toggle_btn);

    let ws_paned = (gtk.gtk_paned_new)(GTK_ORIENTATION_HORIZONTAL);
    let container = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 4);
    (gtk.gtk_widget_set_size_request)(container, 250, -1);
    let header_label = (gtk.gtk_label_new)(cstr("Files (No Folder)").as_ptr());
    (gtk.gtk_label_set_xalign)(header_label, 0.0);
    (gtk.gtk_box_pack_start)(container, header_label, 0, 0, 4);

    let btn_row = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 4);
    let mut btns = [std::ptr::null_mut(); 3];
    for (slot, (lbl, tip)) in btns.iter_mut().zip([
        ("Open…", "Open Folder as Workspace"),
        ("Refresh", "Refresh Workspace Folder Tree"),
        ("Quick Open", "Quick Open File (Ctrl+Alt+O)"),
    ]) {
        let b = (gtk.gtk_button_new_with_label)(cstr(lbl).as_ptr());
        (gtk.gtk_widget_set_tooltip_text)(b, cstr(tip).as_ptr());
        (gtk.gtk_box_pack_start)(btn_row, b, 1, 1, 0);
        *slot = b;
    }
    (gtk.gtk_box_pack_start)(container, btn_row, 0, 0, 2);

    let scroll = (gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
    let list_box = (gtk.gtk_list_box_new)();
    gtk.set_accessible_name(list_box, "Workspace Files");
    (gtk.gtk_container_add)(scroll, list_box);
    (gtk.gtk_box_pack_start)(container, scroll, 1, 1, 0);
    (gtk.gtk_paned_pack1)(ws_paned, container, 0, 0);
    (gtk.gtk_paned_pack2)(ws_paned, notebook, 1, 0);
    (gtk.gtk_paned_set_position)(ws_paned, 250);
    (
        WorkspaceSidebar {
            container,
            header_label,
            list_box,
            buttons: [toggle_btn, btns[0], btns[1], btns[2]],
            quick_open_state: std::ptr::null_mut(),
            visible: false,
            tree: WorkspaceTree::default(),
        },
        ws_paned,
    )
}

pub(crate) unsafe fn connect_signals(app: &LinuxApp, app_ptr: GPointer) {
    type C2 = unsafe extern "C" fn(GPointer, GPointer);
    type CR = unsafe extern "C" fn(GPointer, GPointer, GPointer);
    let cb2 = |f: C2| -> GCallback { std::mem::transmute::<C2, GCallback>(f) };
    let handlers: [C2; 4] = [
        on_toggle_workspace,
        on_open_workspace_folder,
        on_refresh_workspace,
        on_quick_open_clicked,
    ];
    for (w, f) in app.workspace.buttons.into_iter().zip(handlers) {
        app.gtk.connect(w, "clicked", cb2(f), app_ptr);
    }
    let cb_row = std::mem::transmute::<CR, GCallback>(on_workspace_row_activated);
    app.gtk
        .connect(app.workspace.list_box, "row-activated", cb_row, app_ptr);
}

pub(crate) unsafe fn ensure_workspace_root(app: &mut LinuxApp) {
    if !app.workspace.tree.is_empty() {
        return;
    }
    let dir = app
        .active_index()
        .and_then(|i| app.tabs.get(i)?.path.as_deref())
        .and_then(|p| Path::new(p).parent())
        .map(Path::to_path_buf);
    if let Some(root) = dir {
        app.workspace.tree = WorkspaceTree::scan(&root);
    }
}

pub(crate) unsafe fn populate_workspace_list(app: &mut LinuxApp) {
    let gtk_ptr = std::ptr::from_ref(&app.gtk).cast_mut().cast();
    (app.gtk.gtk_container_foreach)(app.workspace.list_box, destroy_child_widget, gtk_ptr);
    let hdr = format_workspace_header(&app.workspace.tree);
    (app.gtk.gtk_label_set_text)(app.workspace.header_label, cstr(&hdr).as_ptr());

    let rows = app.workspace.tree.visible_rows();
    if rows.is_empty() {
        let msg = if app.workspace.tree.is_empty() {
            "No folder open — click Open…"
        } else {
            "(Empty folder)"
        };
        insert_list_label(&app.gtk, app.workspace.list_box, msg);
    } else {
        for row in rows.iter().take(MAX_VISIBLE_TREE_ROWS) {
            insert_list_label(&app.gtk, app.workspace.list_box, &format_workspace_row(row));
        }
        if rows.len() > MAX_VISIBLE_TREE_ROWS {
            let more = rows.len() - MAX_VISIBLE_TREE_ROWS;
            let notice = format!("(… {more} more items — use Quick Open)");
            insert_list_label(&app.gtk, app.workspace.list_box, &notice);
        }
    }
    (app.gtk.gtk_widget_show_all)(app.workspace.list_box);
}

pub(crate) unsafe fn toggle_workspace_tree(app: &mut LinuxApp) {
    if !app.workspace.visible {
        ensure_workspace_root(app);
    }
    app.workspace.visible = !app.workspace.visible;
    (app.gtk.gtk_widget_set_visible)(app.workspace.container, i32::from(app.workspace.visible));
    if app.workspace.visible {
        populate_workspace_list(app);
    }
}

pub(crate) unsafe fn open_workspace_folder_dialog(app: &mut LinuxApp) {
    let Some(folder) = app.choose_file(
        GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER,
        "Open Folder as Workspace",
    ) else {
        if app.workspace.tree.is_empty() {
            set_status_notice(app, "Workspace: open a folder first");
        }
        return;
    };
    close_quick_open_if_open(app);
    app.workspace.tree = WorkspaceTree::scan(Path::new(&folder));
    app.workspace.visible = true;
    (app.gtk.gtk_widget_set_visible)(app.workspace.container, 1);
    populate_workspace_list(app);
    let notice = format_workspace_status(&app.workspace.tree);
    set_status_notice(app, &notice);
}

pub(crate) unsafe fn refresh_workspace(app: &mut LinuxApp) {
    if !rescan_preserving_expanded(&mut app.workspace.tree) {
        set_status_notice(app, "Workspace: open a folder first");
        return;
    }
    close_quick_open_if_open(app);
    populate_workspace_list(app);
    let notice = format_workspace_status(&app.workspace.tree);
    set_status_notice(app, &notice);
}

unsafe fn run_app_cb(data: GPointer, f: unsafe fn(&mut LinuxApp)) {
    if !data.is_null() {
        f(&mut *(data as *mut LinuxApp));
    }
}
unsafe extern "C" fn on_toggle_workspace(_b: GPointer, d: GPointer) {
    run_app_cb(d, toggle_workspace_tree);
}
unsafe extern "C" fn on_open_workspace_folder(_b: GPointer, d: GPointer) {
    run_app_cb(d, open_workspace_folder_dialog);
}
unsafe extern "C" fn on_refresh_workspace(_b: GPointer, d: GPointer) {
    run_app_cb(d, refresh_workspace);
}
unsafe extern "C" fn on_quick_open_clicked(_b: GPointer, d: GPointer) {
    run_app_cb(d, open_quick_open_dialog);
}

unsafe extern "C" fn on_workspace_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    if row.is_null() || data.is_null() {
        return;
    }
    let app = &mut *(data as *mut LinuxApp);
    let idx = (app.gtk.gtk_list_box_row_get_index)(row);
    if idx < 0 || (idx as usize) >= MAX_VISIBLE_TREE_ROWS {
        return;
    }
    match resolve_row_activation(&mut app.workspace.tree, idx as usize) {
        Some(RowAction::ToggledDir(_)) => populate_workspace_list(app),
        Some(RowAction::OpenFile(path)) => match path.to_str() {
            Some(p) => app.open_path(p),
            None => set_status_notice(app, "Workspace: non-UTF-8 file path"),
        },
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_workspace(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("notezero_ws_gtk_{tag}_{nanos}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).expect("mkdir");
        fs::create_dir_all(dir.join("docs")).expect("mkdir");
        fs::write(dir.join("README.md"), "# NoteZero\n").expect("w");
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").expect("w");
        fs::write(dir.join("docs/guide.md"), "guide\n").expect("w");
        dir
    }

    #[test]
    fn format_workspace_header_and_rows() {
        assert_eq!(
            format_workspace_header(&WorkspaceTree::default()),
            "Files (No Folder)"
        );
        let root = make_temp_workspace("hdr");
        let hdr = format_workspace_header(&WorkspaceTree::scan(&root));
        assert!(hdr.starts_with("Files · ") && hdr.contains("(3)"), "{hdr}");
        let _ = fs::remove_dir_all(&root);

        let row = |name: &str, is_dir, depth, expanded| WorkspaceRow {
            name: name.into(),
            rel_path: name.into(),
            full_path: PathBuf::from("/tmp/x"),
            is_dir,
            depth,
            expanded,
        };
        assert_eq!(format_workspace_row(&row("src", true, 0, false)), "▸ src");
        assert_eq!(format_workspace_row(&row("src", true, 1, true)), "  ▾ src");
        let long = format_workspace_row(&row(&"日本語ファイル名_".repeat(8), false, 2, false));
        assert!(long.starts_with("      ") && long.ends_with('…'));
    }

    #[test]
    fn resolve_row_activation_toggles_dirs_and_opens_files() {
        assert_eq!(
            resolve_row_activation(&mut WorkspaceTree::default(), 0),
            None
        );
        let root = make_temp_workspace("act");
        let mut tree = WorkspaceTree::scan(&root);
        assert_eq!(
            resolve_row_activation(&mut tree, 0),
            Some(RowAction::ToggledDir("docs".into()))
        );
        let expected = Some(RowAction::OpenFile(root.join("docs/guide.md")));
        assert_eq!(resolve_row_activation(&mut tree, 1), expected);
        assert_eq!(
            resolve_row_activation(&mut tree, 0),
            Some(RowAction::ToggledDir("docs".into()))
        );
        assert_eq!(resolve_row_activation(&mut tree, 99), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rescan_preserving_expanded_keeps_open_dirs_and_prunes_deleted() {
        assert!(!rescan_preserving_expanded(&mut WorkspaceTree::default()));
        let root = make_temp_workspace("rescan");
        let mut tree = WorkspaceTree::scan(&root);
        tree.toggle_dir("src");
        tree.toggle_dir("docs");
        fs::write(root.join("src/lib.rs"), "pub fn ok() {}\n").expect("lib");
        let _ = fs::remove_dir_all(root.join("docs"));
        assert!(rescan_preserving_expanded(&mut tree));
        let rows = tree.visible_rows();
        assert!(rows.iter().any(|r| r.rel_path == "src/lib.rs"));
        assert!(rows.iter().any(|r| r.rel_path == "src" && r.expanded));
        assert!(!rows.iter().any(|r| r.rel_path == "docs"));
        assert!(format_workspace_status(&tree).contains("3 files"));
        let _ = fs::remove_dir_all(&root);
    }
}
