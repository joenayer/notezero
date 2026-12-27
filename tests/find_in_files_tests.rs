use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use notezero::core::find_in_files::{
    glob_match, is_likely_binary, parse_glob_filters, search_directory,
    search_directory_cancellable, FindInFilesOptions,
};
use notezero::core::search::SearchMode;

fn temp_test_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("notezero_fif_{tag}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn glob_match_supports_wildcards_doublestar_braces_and_case() {
    assert!(glob_match("*.rs", "main.rs", false));
    assert!(glob_match("**/*.rs", "src/core/search.rs", false));
    assert!(glob_match("src/**/mod.rs", "src/a/b/mod.rs", false));
    assert!(glob_match("*.{rs,md}", "README.md", false));
    assert!(glob_match("*.{rs,md}", "lib.rs", false));
    assert!(!glob_match("*.{rs,md}", "notes.txt", false));
    assert!(glob_match("file?.txt", "file1.txt", false));
    assert!(!glob_match("file?.txt", "file12.txt", false));
    assert!(glob_match("*.MD", "readme.md", true));
    assert!(!glob_match("*.MD", "readme.md", false));
}

#[test]
fn parse_glob_filters_splits_commas_semicolons_and_inline_excludes() {
    let (inc, exc) = parse_glob_filters("*.rs; *.md, !target/**", "dist/**, *.min.js");
    assert_eq!(inc, vec!["**/*.rs", "**/*.md"]);
    assert_eq!(exc, vec!["target/**", "dist/**", "**/*.min.js"]);
}

#[test]
fn binary_detection_allows_utf16_bom_but_rejects_raw_nul() {
    let utf16_le = [0xFF, 0xFE, b'H', 0x00, b'i', 0x00];
    let utf16_be = [0xFE, 0xFF, 0x00, b'H', 0x00, b'i'];
    let png_like = [0x89, b'P', b'N', b'G', 0x00, 0x0D, 0x0A];
    assert!(!is_likely_binary(&utf16_le));
    assert!(!is_likely_binary(&utf16_be));
    assert!(is_likely_binary(&png_like));
    assert!(!is_likely_binary(b"plain ascii utf-8 text\n"));
}

#[test]
fn search_directory_respects_globs_default_excludes_binary_and_open_buffers() {
    let root = temp_test_dir("basic");
    let _ = fs::create_dir_all(root.join("src"));
    let _ = fs::create_dir_all(root.join("target"));
    let _ = fs::create_dir_all(root.join(".git"));

    let _ = fs::write(
        root.join("src/alpha.rs"),
        "fn alpha() {\n    let needle = 42;\n}\n",
    );
    let _ = fs::write(root.join("src/notes.md"), "# Heading\nneedle in markdown\n");
    let _ = fs::write(root.join("target/generated.rs"), "needle in target\n");
    let _ = fs::write(root.join(".git/config"), "needle in git\n");
    let _ = fs::write(
        root.join("src/blob.bin"),
        [0x01, 0x00, b'n', b'e', b'e', b'd', b'l', b'e'],
    );

    let mut opts = FindInFilesOptions::new(root.clone(), "needle");
    opts.include_globs = "*.rs, *.md".to_owned();
    let res = search_directory(&opts, &[]);
    assert_eq!(res.files_matched, 2);
    assert_eq!(res.matches.len(), 2);
    assert_eq!(res.matches[0].line_1based, 2);
    assert_eq!(res.matches[0].col_1based, 9);
    assert_eq!(res.matches[1].line_1based, 2);

    // Open-buffer priority: unsaved buffer replaces disk content.
    let unsaved = vec![(
        root.join("src/alpha.rs"),
        "fn alpha() {}\n// no match here\n".to_owned(),
    )];
    let res2 = search_directory(&opts, &unsaved);
    assert_eq!(res2.files_matched, 1);
    assert_eq!(res2.matches.len(), 1);
    assert!(res2.matches[0].rel_path.ends_with("notes.md"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn search_directory_supports_regex_and_match_caps() {
    let root = temp_test_dir("regex");
    let _ = fs::write(root.join("code.rs"), "err_100\nerr_200\nerr_300\nok_400\n");
    let mut opts = FindInFilesOptions::new(root.clone(), r"err_\d+");
    opts.mode = SearchMode::Regex;
    opts.max_total_matches = 2;
    let res = search_directory(&opts, &[]);
    assert_eq!(res.matches.len(), 2);
    assert!(res.truncated);
    assert_eq!(res.matches[0].line_1based, 1);
    assert_eq!(res.matches[1].line_1based, 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn search_directory_cancellable_stops_immediately_when_cancelled() {
    let root = temp_test_dir("cancel");
    for i in 0..8 {
        let _ = fs::write(
            root.join(format!("file_{i}.rs")),
            "let needle = 1;\nlet needle = 2;\n",
        );
    }
    let opts = FindInFilesOptions::new(root.clone(), "needle");

    let pre_cancelled = AtomicBool::new(true);
    let aborted = search_directory_cancellable(&opts, &[], &pre_cancelled);
    assert!(aborted.cancelled);
    assert_eq!(aborted.files_searched, 0);
    assert!(aborted.matches.is_empty());

    let active = AtomicBool::new(false);
    let completed = search_directory_cancellable(&opts, &[], &active);
    assert!(!completed.cancelled);
    assert_eq!(completed.files_matched, 8);
    assert_eq!(completed.matches.len(), 16);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn issue_199_validate_search_query_rejects_invalid_regex() {
    let root = temp_test_dir("invalid_regex");
    for bad in ["[unclosed", "(abc", r"\"] {
        let mut opts = FindInFilesOptions::new(root.clone(), bad);
        opts.mode = SearchMode::Regex;
        let err = notezero::core::find_in_files::validate_search_query(&opts)
            .expect_err("invalid regex must be rejected");
        assert!(
            err.contains("Invalid regular expression"),
            "expected invalid regex diagnostic for {bad:?}, got: {err:?}"
        );

        // Literal Normal and Extended modes treat metacharacters as plain text.
        opts.mode = SearchMode::Normal;
        assert!(notezero::core::find_in_files::validate_search_query(&opts).is_ok());
        opts.mode = SearchMode::Extended;
        assert!(notezero::core::find_in_files::validate_search_query(&opts).is_ok());
    }

    let mut valid = FindInFilesOptions::new(root.clone(), r"err_\d+");
    valid.mode = SearchMode::Regex;
    assert!(notezero::core::find_in_files::validate_search_query(&valid).is_ok());

    let _ = fs::remove_dir_all(&root);
}
