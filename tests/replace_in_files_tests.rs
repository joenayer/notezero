//! Integration tests for pure-Rust `Replace in Files` (`notezero::core::replace_in_files`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use notezero::core::encoding::{encode_bytes, Encoding, LineEnding};
use notezero::core::find_in_files::FindInFilesOptions;
use notezero::core::replace_in_files::{
    replace_in_directory, replace_in_directory_cancellable, ReplaceInFilesOptions,
};
use notezero::core::search::SearchMode;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nz_rif_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn replace_in_directory_dry_run_then_writes_and_preserves_crlf_and_bom() {
    let dir = TempDir::new("basic");
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    let f1 = dir.path().join("a.txt");
    let f2 = sub.join("b.txt");
    let untouched = dir.path().join("untouched.txt");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(b"foo one\r\nfoo two\r\n");
    fs::write(&f1, &bom_bytes).unwrap();
    fs::write(&f2, "hello foo world\n").unwrap();
    fs::write(&untouched, "nothing to change here\n").unwrap();
    let untouched_mtime = fs::metadata(&untouched).unwrap().modified().unwrap();

    let search = FindInFilesOptions::new(dir.path().to_path_buf(), "foo");
    let mut dry = ReplaceInFilesOptions::new(search.clone(), "bar");
    dry.dry_run = true;
    let preview = replace_in_directory(&dry).unwrap();
    assert_eq!(preview.files_scanned, 3);
    assert_eq!(preview.files_modified, 2);
    assert_eq!(preview.total_replacements, 3);
    assert!(preview.outcomes.iter().all(|o| !o.written));
    assert_eq!(fs::read(&f1).unwrap(), bom_bytes);

    let live = ReplaceInFilesOptions::new(search, "bar");
    let res = replace_in_directory(&live).unwrap();
    assert_eq!(res.files_modified, 2);
    assert_eq!(res.total_replacements, 3);
    assert!(res.outcomes.iter().all(|o| o.written));

    let f1_after = fs::read(&f1).unwrap();
    assert!(f1_after.starts_with(&[0xEF, 0xBB, 0xBF]));
    assert_eq!(&f1_after[3..], b"bar one\r\nbar two\r\n");
    assert_eq!(fs::read_to_string(&f2).unwrap(), "hello bar world\n");
    assert_eq!(
        fs::read_to_string(&untouched).unwrap(),
        "nothing to change here\n"
    );
    assert_eq!(
        fs::metadata(&untouched).unwrap().modified().unwrap(),
        untouched_mtime
    );
}

#[test]
fn replace_in_directory_skips_dirty_open_tabs_binary_large_hidden_and_globs() {
    let dir = TempDir::new("skips");
    let dirty = dir.path().join("dirty.rs");
    let clean = dir.path().join("clean.rs");
    let bin = dir.path().join("blob.rs");
    let ignored = dir.path().join("notes.md");
    let excluded = dir.path().join("gen.rs");
    let big = dir.path().join("big.rs");
    let hidden = dir.path().join(".secret.rs");
    let nm = dir.path().join("node_modules");
    fs::create_dir_all(&nm).unwrap();
    let nm_file = nm.join("pkg.rs");
    fs::write(&dirty, "foo dirty\n").unwrap();
    fs::write(&clean, "foo clean\n").unwrap();
    fs::write(&bin, b"foo\0binary").unwrap();
    fs::write(&ignored, "foo md\n").unwrap();
    fs::write(&excluded, "foo excluded\n").unwrap();
    fs::write(&big, "foo ".repeat(200)).unwrap();
    fs::write(&hidden, "foo hidden\n").unwrap();
    fs::write(&nm_file, "foo dep\n").unwrap();

    let mut search = FindInFilesOptions::new(dir.path().to_path_buf(), "foo");
    search.include_globs = "*.rs".to_owned();
    search.exclude_globs = "gen.rs".to_owned();
    search.max_file_bytes = 128;

    let mut opts = ReplaceInFilesOptions::new(search.clone(), "baz");
    opts.skip_dirty_open_paths = vec![dirty.clone()];
    let res = replace_in_directory(&opts).unwrap();

    assert_eq!(res.files_modified, 1);
    assert_eq!(res.total_replacements, 1);
    assert_eq!(res.files_skipped_dirty, 1);
    assert_eq!(res.files_skipped_binary, 1);
    assert_eq!(res.files_skipped_large, 1);
    assert_eq!(fs::read_to_string(&dirty).unwrap(), "foo dirty\n");
    assert_eq!(fs::read_to_string(&clean).unwrap(), "baz clean\n");
    assert_eq!(fs::read_to_string(&ignored).unwrap(), "foo md\n");
    assert_eq!(fs::read_to_string(&excluded).unwrap(), "foo excluded\n");
    assert_eq!(fs::read_to_string(&hidden).unwrap(), "foo hidden\n");
    assert_eq!(fs::read_to_string(&nm_file).unwrap(), "foo dep\n");

    // Enabling include_hidden reaches .secret.rs while still skipping node_modules
    let mut search_hidden = search;
    search_hidden.include_hidden = true;
    let mut opts_hidden = ReplaceInFilesOptions::new(search_hidden, "baz");
    opts_hidden.skip_dirty_open_paths = vec![dirty];
    let res_hidden = replace_in_directory(&opts_hidden).unwrap();
    assert_eq!(res_hidden.files_modified, 1);
    assert_eq!(fs::read_to_string(&hidden).unwrap(), "baz hidden\n");
    assert_eq!(fs::read_to_string(&nm_file).unwrap(), "foo dep\n");
}

#[test]
fn replace_in_directory_preserves_utf16_and_refuses_lossy_ansi() {
    let dir = TempDir::new("encodings");
    let le = dir.path().join("le.txt");
    let be = dir.path().join("be.txt");
    let cp1252 = dir.path().join("ansi.txt");
    let (le_bytes, _) = encode_bytes("foo alpha\n", Encoding::Utf16Le, LineEnding::Crlf);
    let (be_bytes, _) = encode_bytes("foo beta\n", Encoding::Utf16Be, LineEnding::Lf);
    fs::write(&le, &le_bytes).unwrap();
    fs::write(&be, &be_bytes).unwrap();
    // Valid CP1252 byte 0xE9 ('é') + ASCII "foo"
    fs::write(&cp1252, b"caf\xE9 foo\n").unwrap();

    // UTF-16 LE & BE round-trip cleanly with BOMs preserved
    let mut search_u16 = FindInFilesOptions::new(dir.path().to_path_buf(), "foo");
    search_u16.include_globs = "le.txt, be.txt".to_owned();
    let res_u16 = replace_in_directory(&ReplaceInFilesOptions::new(search_u16, "bar")).unwrap();
    assert_eq!(res_u16.files_modified, 2);
    let le_after = fs::read(&le).unwrap();
    let be_after = fs::read(&be).unwrap();
    assert!(le_after.starts_with(&[0xFF, 0xFE]));
    assert!(be_after.starts_with(&[0xFE, 0xFF]));
    assert_eq!(
        le_after,
        encode_bytes("bar alpha\n", Encoding::Utf16Le, LineEnding::Crlf).0
    );
    assert_eq!(
        be_after,
        encode_bytes("bar beta\n", Encoding::Utf16Be, LineEnding::Lf).0
    );

    // Non-CP1252 replacement into a CP1252 file is refused rather than silently corrupted to '?'
    let mut search_ansi = FindInFilesOptions::new(dir.path().to_path_buf(), "foo");
    search_ansi.include_globs = "ansi.txt".to_owned();
    let res_ansi = replace_in_directory(&ReplaceInFilesOptions::new(search_ansi, "🚀")).unwrap();
    assert_eq!(res_ansi.files_modified, 0);
    assert_eq!(res_ansi.files_errored, 1);
    assert_eq!(fs::read(&cp1252).unwrap(), b"caf\xE9 foo\n");
}

#[test]
fn replace_in_directory_rejects_invalid_regex_and_honors_output_cap() {
    let dir = TempDir::new("regex");
    let f = dir.path().join("code.txt");
    fs::write(&f, "item_12 item_34\n").unwrap();

    // Invalid regex fails immediately with Err
    let mut bad_search = FindInFilesOptions::new(dir.path().to_path_buf(), "[unterminated");
    bad_search.mode = SearchMode::Regex;
    assert!(replace_in_directory(&ReplaceInFilesOptions::new(bad_search, "X")).is_err());

    // Output cap refuses runaway expansion without modifying the file
    let search_cap = FindInFilesOptions::new(dir.path().to_path_buf(), "item");
    let mut cap_opts = ReplaceInFilesOptions::new(search_cap, &"LONG".repeat(20));
    cap_opts.max_output_bytes = 32;
    let cap_res = replace_in_directory(&cap_opts).unwrap();
    assert_eq!(cap_res.files_modified, 0);
    assert_eq!(cap_res.files_errored, 1);
    assert_eq!(fs::read_to_string(&f).unwrap(), "item_12 item_34\n");

    // Valid regex + cancellation then live execution
    let mut search = FindInFilesOptions::new(dir.path().to_path_buf(), r"item_[0-9]+");
    search.mode = SearchMode::Regex;
    let opts = ReplaceInFilesOptions::new(search, "ITEM");

    let cancelled = AtomicBool::new(true);
    let cancel_res = replace_in_directory_cancellable(&opts, &cancelled).unwrap();
    assert!(cancel_res.cancelled);
    assert_eq!(cancel_res.files_modified, 0);
    assert_eq!(fs::read_to_string(&f).unwrap(), "item_12 item_34\n");

    let live_res = replace_in_directory(&opts).unwrap();
    assert_eq!(live_res.files_modified, 1);
    assert_eq!(live_res.total_replacements, 2);
    assert_eq!(fs::read_to_string(&f).unwrap(), "ITEM ITEM\n");
}

#[cfg(unix)]
#[test]
fn replace_in_directory_refuses_file_and_directory_symlinks() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new("symlink");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let target = outside.join("outside.txt");
    fs::write(&target, "foo secret\n").unwrap();

    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    symlink(&target, sub.join("link.txt")).unwrap();
    symlink(&outside, sub.join("linked_dir")).unwrap();

    let search = FindInFilesOptions::new(sub, "foo");
    let opts = ReplaceInFilesOptions::new(search, "bar");
    let res = replace_in_directory(&opts).unwrap();
    assert_eq!(res.files_modified, 0);
    assert_eq!(res.files_skipped_symlink, 2);
    assert_eq!(fs::read_to_string(&target).unwrap(), "foo secret\n");
}
