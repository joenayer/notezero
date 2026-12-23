//! Regression tests for Issue #119: CLI `--export-pdf` and `--export-html` must refuse
//! symlink output targets (live and dangling) and write regular outputs atomically without
//! leaving temporary files behind.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "notezero_cli_export_119_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test temp dir");
    dir
}

fn notezero_bin() -> &'static str {
    env!("CARGO_BIN_EXE_notezero")
}

fn has_leftover_tmp(dir: &Path) -> bool {
    fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.contains(".notezero.tmp.") || n.ends_with(".nz.tmp"))
        })
}

#[cfg(unix)]
#[test]
fn cli_export_pdf_and_html_refuse_live_and_dangling_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir("symlinks");
    let src = dir.join("doc.md");
    let sentinel = dir.join("sentinel.txt");
    fs::write(&src, "# Hello\n\nBody text.\n").expect("write doc.md");
    fs::write(&sentinel, "DO_NOT_OVERWRITE").expect("write sentinel");

    let live_pdf = dir.join("out.pdf");
    let live_html = dir.join("out.html");
    symlink(&sentinel, &live_pdf).expect("create live pdf symlink");
    symlink(&sentinel, &live_html).expect("create live html symlink");

    for (flag, out) in [("--export-pdf", &live_pdf), ("--export-html", &live_html)] {
        let output = Command::new(notezero_bin())
            .args([flag, src.to_str().unwrap(), out.to_str().unwrap()])
            .output()
            .expect("run notezero");
        assert!(
            !output.status.success(),
            "{flag} must fail on live symlink, got status {:?}, stderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        assert!(
            stderr.contains("symlink") || stderr.contains("symbolic link"),
            "{flag} stderr should mention symlink, got: {stderr}"
        );
        assert_eq!(
            fs::read_to_string(&sentinel).expect("read sentinel"),
            "DO_NOT_OVERWRITE",
            "{flag} must not overwrite symlink target"
        );
        assert!(
            fs::symlink_metadata(out)
                .expect("symlink metadata")
                .file_type()
                .is_symlink(),
            "{flag} must leave symlink untouched"
        );
    }

    let missing_target = dir.join("never_created.txt");
    let dangling_pdf = dir.join("dangling.pdf");
    let dangling_html = dir.join("dangling.html");
    symlink(&missing_target, &dangling_pdf).expect("create dangling pdf symlink");
    symlink(&missing_target, &dangling_html).expect("create dangling html symlink");

    for (flag, out) in [
        ("--export-pdf", &dangling_pdf),
        ("--export-html", &dangling_html),
    ] {
        let output = Command::new(notezero_bin())
            .args([flag, src.to_str().unwrap(), out.to_str().unwrap()])
            .output()
            .expect("run notezero");
        assert!(
            !output.status.success(),
            "{flag} must fail on dangling symlink"
        );
        assert!(
            !missing_target.exists(),
            "{flag} must not create dangling symlink target"
        );
    }

    assert!(!has_leftover_tmp(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_export_pdf_and_html_write_regular_files_atomically_and_reject_directory() {
    let dir = temp_dir("regular");
    let src = dir.join("doc.md");
    fs::write(&src, "# Report\n\nAtomic export test.\n").expect("write doc.md");

    let pdf_out = dir.join("report.pdf");
    let html_out = dir.join("report.html");
    fs::write(&pdf_out, "stale").expect("seed existing pdf");
    fs::write(&html_out, "stale").expect("seed existing html");

    let pdf_res = Command::new(notezero_bin())
        .args([
            "--export-pdf",
            src.to_str().unwrap(),
            pdf_out.to_str().unwrap(),
        ])
        .output()
        .expect("run --export-pdf");
    assert!(
        pdf_res.status.success(),
        "--export-pdf failed: {}",
        String::from_utf8_lossy(&pdf_res.stderr)
    );
    let pdf_bytes = fs::read(&pdf_out).expect("read pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-1.4"));

    let html_res = Command::new(notezero_bin())
        .args([
            "--export-html",
            src.to_str().unwrap(),
            html_out.to_str().unwrap(),
        ])
        .output()
        .expect("run --export-html");
    assert!(
        html_res.status.success(),
        "--export-html failed: {}",
        String::from_utf8_lossy(&html_res.stderr)
    );
    let html_text = fs::read_to_string(&html_out).expect("read html");
    assert!(html_text.starts_with("<!DOCTYPE html>"));

    // Directory target must fail cleanly without leaving temp files.
    let sub = dir.join("out_dir");
    fs::create_dir(&sub).expect("create subdir");
    let dir_res = Command::new(notezero_bin())
        .args(["--export-pdf", src.to_str().unwrap(), sub.to_str().unwrap()])
        .output()
        .expect("run --export-pdf on dir");
    assert!(!dir_res.status.success());

    assert!(!has_leftover_tmp(&dir));
    let _ = fs::remove_dir_all(&dir);
}
