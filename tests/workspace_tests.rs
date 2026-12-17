use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use notezero::core::workspace::WorkspaceTree;

fn temp_workspace_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("notezero_ws_{label}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn workspace_scan_skips_ignored_dirs_and_supports_expand_collapse() {
    let root = temp_workspace_dir("scan");
    let _ = fs::create_dir_all(root.join("src"));
    let _ = fs::create_dir_all(root.join(".git"));
    let _ = fs::create_dir_all(root.join("target/debug"));
    let _ = fs::write(root.join("README.md"), "# NoteZero\n");
    let _ = fs::write(root.join("src/main.rs"), "fn main() {}\n");
    let _ = fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n");
    let _ = fs::write(root.join("target/debug/out.bin"), "ignored");

    let mut tree = WorkspaceTree::scan(&root);
    assert!(tree.total_files() == 2);
    assert!(tree.entries().iter().all(|e| !e.rel_path.contains(".git")));
    assert!(tree
        .entries()
        .iter()
        .all(|e| !e.rel_path.contains("target")));

    // Top-level shows `src` dir (collapsed by default) and `README.md`.
    let initial = tree.visible_rows();
    assert_eq!(initial.len(), 2);
    assert!(initial[0].is_dir && initial[0].name == "src" && !initial[0].expanded);
    assert!(!initial[1].is_dir && initial[1].name == "README.md");

    // Expanding `src` reveals `src/main.rs` at depth 1.
    tree.toggle_dir("src");
    let expanded = tree.visible_rows();
    assert_eq!(expanded.len(), 3);
    assert_eq!(expanded[1].name, "main.rs");
    assert_eq!(expanded[1].depth, 1);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn workspace_fuzzy_quick_open_ranks_exact_and_subsequence_matches() {
    let root = temp_workspace_dir("quickopen");
    let _ = fs::create_dir_all(root.join("docs"));
    let _ = fs::create_dir_all(root.join("src/core"));
    let _ = fs::write(root.join("docs/ARCHITECTURE.md"), "arch");
    let _ = fs::write(root.join("src/core/split_compare.rs"), "diff");
    let _ = fs::write(root.join("src/core/spellcheck.rs"), "spell");

    let tree = WorkspaceTree::scan(&root);
    let matches = tree.fuzzy_search_files("splcmp", 10);
    assert!(!matches.is_empty());
    assert!(matches[0].rel_path.ends_with("split_compare.rs"));

    let all = tree.fuzzy_search_files("", 10);
    assert_eq!(all.len(), 3);

    let _ = fs::remove_dir_all(&root);
}
