//! Linux GTK 3 Print (`Ctrl+P`) and Print Preview powered by pure-Rust Visual PDF 1.4 + CUPS (`lp`).
//!
//! Renders the active document via `export_ui::build_export_bytes(..., ExportKind::Pdf)`, writes a
//! private `0600` temp PDF, and submits it to CUPS (`lp`) with strict argv-only argument validation
//! or opens Print Preview (`xdg-open`). Zero external crates, 0 B Win64 PE delta.

use std::ffi::c_int;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use notezero::core::compact_sort_by;

use crate::linux::export_ui::{self, ExportKind};
use crate::linux::gtk_ffi::cstr;
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{fold_gutter_gtk, LinuxApp};

const RESP_CANCEL: c_int = 0;
const RESP_PRINT: c_int = 1;
const RESP_SAVE_PDF: c_int = 2;
const RESP_PREVIEW: c_int = 3;
const MAX_PRINT_COPIES: u32 = 99;
const MAX_PAGE_RANGE_SEGMENTS: usize = 32;

static PRINT_ACTIVE: AtomicBool = AtomicBool::new(false);
static TEMP_PDF_SEQ: AtomicU64 = AtomicU64::new(1);

struct PrintGuard;
impl Drop for PrintGuard {
    fn drop(&mut self) {
        PRINT_ACTIVE.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrintJobSpec {
    pub(crate) printer: Option<String>,
    pub(crate) copies: u32,
    pub(crate) job_title: String,
    pub(crate) page_ranges: Option<String>,
}

fn is_valid_printer_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, '/' | '#' | '@' | ':'))
}

/// Parses `lpstat -e` and `lpstat -d` (`LC_ALL=C`) stdout into `(sorted_printers, default_printer)`.
pub(crate) fn parse_lpstat_printers(
    lpstat_e_stdout: &str,
    lpstat_d_stdout: &str,
) -> (Vec<String>, Option<String>) {
    let mut printers: Vec<String> = lpstat_e_stdout
        .lines()
        .map(str::trim)
        .filter(|name| is_valid_printer_name(name))
        .map(str::to_owned)
        .collect();
    compact_sort_by(&mut printers, |a, b| a.cmp(b));
    printers.dedup();

    let mut default_printer = None;
    for line in lpstat_d_stdout.lines() {
        if let Some((lhs, rhs)) = line.split_once(':') {
            if lhs
                .trim()
                .eq_ignore_ascii_case("system default destination")
            {
                let cand = rhs.trim();
                if is_valid_printer_name(cand) {
                    default_printer = Some(cand.to_owned());
                    break;
                }
            }
        }
    }
    if let Some(ref def) = default_printer {
        if !printers.iter().any(|p| p == def) {
            printers.push(def.clone());
            compact_sort_by(&mut printers, |a, b| a.cmp(b));
            printers.dedup();
        }
    }
    (printers, default_printer)
}

/// Validates a CUPS page-range string (e.g. `"1, 3-5, 8"`), rejecting malformed or unsafe input.
pub(crate) fn validate_page_ranges(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut normalized = Vec::new();
    for seg in trimmed.split(',') {
        if normalized.len() >= MAX_PAGE_RANGE_SEGMENTS {
            return Err(format!(
                "Too many page range segments (max {MAX_PAGE_RANGE_SEGMENTS})."
            ));
        }
        let s = seg.trim();
        if s.is_empty() {
            return Err("Empty page range segment.".to_owned());
        }
        if let Some((a_raw, b_raw)) = s.split_once('-') {
            let a_s = a_raw.trim();
            let b_s = b_raw.trim();
            if !a_s.chars().all(|c| c.is_ascii_digit()) || !b_s.chars().all(|c| c.is_ascii_digit())
            {
                return Err(format!("Invalid page range: {s}"));
            }
            let a: u32 = a_s
                .parse()
                .map_err(|_| format!("Invalid page number: {a_s}"))?;
            let b: u32 = b_s
                .parse()
                .map_err(|_| format!("Invalid page number: {b_s}"))?;
            if a == 0 || b < a {
                return Err(format!("Invalid page range bounds: {s}"));
            }
            normalized.push(format!("{a}-{b}"));
        } else {
            if !s.chars().all(|c| c.is_ascii_digit()) {
                return Err(format!("Invalid page number: {s}"));
            }
            let n: u32 = s.parse().map_err(|_| format!("Invalid page number: {s}"))?;
            if n == 0 {
                return Err("Page numbers must be >= 1.".to_owned());
            }
            normalized.push(n.to_string());
        }
    }
    Ok(Some(normalized.join(",")))
}

/// Derives a safe, single-line CUPS print job title from the active document path or tab title.
pub(crate) fn sanitize_print_job_title(doc_path: Option<&str>, tab_title: &str) -> String {
    let raw = doc_path
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or(tab_title);
    let cleaned: String = raw
        .trim()
        .trim_end_matches('*')
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = cleaned
        .trim_start_matches(|c: char| c.is_whitespace() || c == '-')
        .trim();
    if trimmed.is_empty() {
        "NoteZero Document".to_owned()
    } else {
        trimmed.chars().take(80).collect()
    }
}

/// Builds a safe, argv-only argument list for CUPS `lp`, preventing flag injection.
pub(crate) fn build_lp_args(spec: &PrintJobSpec, pdf_path: &Path) -> Result<Vec<String>, String> {
    let path_str = pdf_path
        .to_str()
        .ok_or_else(|| "Print temp PDF path is not valid UTF-8.".to_owned())?;
    if path_str.is_empty() {
        return Err("Print temp PDF path is empty.".to_owned());
    }
    let copies = spec.copies.clamp(1, MAX_PRINT_COPIES);
    let title = sanitize_print_job_title(None, &spec.job_title);
    let mut args = vec!["-t".to_owned(), title, "-n".to_owned(), copies.to_string()];
    if let Some(ref printer) = spec.printer {
        if !is_valid_printer_name(printer) {
            return Err(format!("Invalid printer name: {printer}"));
        }
        args.push("-d".to_owned());
        args.push(printer.clone());
    }
    if let Some(ref raw_ranges) = spec.page_ranges {
        if let Some(valid_ranges) = validate_page_ranges(raw_ranges)? {
            args.push("-P".to_owned());
            args.push(valid_ranges);
        }
    }
    args.push("--".to_owned());
    args.push(path_str.to_owned());
    Ok(args)
}

/// Writes `pdf_bytes` to a newly created `0600` temp PDF file (zero symlink/TOCTOU risk).
pub(crate) fn write_secure_print_pdf(pdf_bytes: &[u8], job_title: &str) -> Result<PathBuf, String> {
    if pdf_bytes.is_empty() {
        return Err("Generated PDF is empty.".to_owned());
    }
    let stem: String = job_title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(32)
        .collect();
    let safe_stem = if stem.is_empty() {
        "doc"
    } else {
        stem.as_str()
    };
    let pid = std::process::id();
    let temp_dir = std::env::temp_dir();

    for _ in 0..16 {
        let seq = TEMP_PDF_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = temp_dir.join(format!("notezero-print-{pid}-{seq}-{safe_stem}.pdf"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(pdf_bytes) {
                    let _ = std::fs::remove_file(&path);
                    return Err(format!("Failed writing temp print PDF: {e}"));
                }
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Failed creating temp print PDF: {e}")),
        }
    }
    Err("Failed to allocate unique temp print PDF path.".to_owned())
}

/// Formats the GTK 3 Print dialog summary body text.
pub(crate) fn format_print_dialog_summary(
    title: &str,
    printers: &[String],
    default_printer: Option<&str>,
    pdf_bytes_len: usize,
) -> String {
    let size = if pdf_bytes_len >= 1024 * 1024 {
        format!("{:.1} MB", pdf_bytes_len as f64 / (1024.0 * 1024.0))
    } else if pdf_bytes_len >= 1024 {
        format!("{:.1} KB", pdf_bytes_len as f64 / 1024.0)
    } else {
        format!("{pdf_bytes_len} B")
    };
    let printer_line = if let Some(def) = default_printer {
        format!(
            "Target printer: {def} (default, {} available)",
            printers.len()
        )
    } else if let Some(first) = printers.first() {
        format!("Target printer: {first} ({} available)", printers.len())
    } else {
        "Target printer: None detected via CUPS (use Save PDF or Print Preview)".to_owned()
    };
    format!("Document: {title}\nRendered Visual PDF: {size}\n{printer_line}")
}

fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Output, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn command: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .map_err(|e| format!("Failed reading command output: {e}"));
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("CUPS command timed out.".to_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Failed waiting on command: {e}"));
            }
        }
    }
}

fn discover_cups_printers() -> (Vec<String>, Option<String>) {
    let run_lpstat = |flag: &str| {
        let mut cmd = Command::new("lpstat");
        cmd.arg(flag).env("LC_ALL", "C");
        run_command_with_timeout(&mut cmd, Duration::from_secs(3))
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    parse_lpstat_printers(&run_lpstat("-e"), &run_lpstat("-d"))
}

fn submit_pdf_to_cups(spec: &PrintJobSpec, pdf_bytes: &[u8]) -> Result<String, String> {
    let temp_path = write_secure_print_pdf(pdf_bytes, &spec.job_title)?;
    let args = match build_lp_args(spec, &temp_path) {
        Ok(a) => a,
        Err(e) => {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
    };
    let mut cmd = Command::new("lp");
    cmd.args(&args).env("LC_ALL", "C");
    let res = run_command_with_timeout(&mut cmd, Duration::from_secs(10));
    let _ = std::fs::remove_file(&temp_path);
    match res {
        Ok(out) if out.status.success() => {
            let info = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if info.is_empty() {
                Ok(format!("Sent \"{}\" to printer.", spec.job_title))
            } else {
                Ok(format!("Print queued: {info}"))
            }
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(if err.is_empty() {
                "CUPS `lp` failed to queue print job.".to_owned()
            } else {
                format!("Print failed: {err}")
            })
        }
        Err(err) if err.contains("timed out") => Err(err),
        Err(_) => Err("CUPS `lp` command not found — use Save PDF instead.".to_owned()),
    }
}

/// Builds argv for `xdg-open` without `--` (rejected by `xdg-utils` 1.1.3); requires `/` path.
pub(crate) fn build_xdg_open_args(pdf_path: &Path) -> Result<Vec<String>, String> {
    let s = pdf_path
        .to_str()
        .ok_or_else(|| "Print preview path is not valid UTF-8.".to_owned())?;
    if !pdf_path.is_absolute() || !s.starts_with('/') || s.contains('\0') {
        return Err("Print preview path must be an absolute path.".to_owned());
    }
    Ok(vec![s.to_owned()])
}

unsafe fn preview_pdf_bytes(app: &mut LinuxApp, title: &str, pdf_bytes: &[u8]) {
    let temp_path = match write_secure_print_pdf(pdf_bytes, title) {
        Ok(p) => p,
        Err(err) => {
            set_status_notice(app, &err);
            return;
        }
    };
    let args = match build_xdg_open_args(&temp_path) {
        Ok(a) => a,
        Err(err) => {
            let _ = std::fs::remove_file(&temp_path);
            set_status_notice(app, &err);
            return;
        }
    };
    match Command::new("xdg-open")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let _ = std::thread::spawn(move || {
                let _ = child.wait();
                std::thread::sleep(Duration::from_secs(60));
                let _ = std::fs::remove_file(&temp_path);
            });
            set_status_notice(app, &format!("Opened Print Preview for \"{title}\"."));
        }
        Err(_) => {
            let _ = std::fs::remove_file(&temp_path);
            set_status_notice(app, "Print Preview unavailable (`xdg-open` not found).");
        }
    }
}

/// Opens a secure temp Visual PDF 1.4 preview of the active tab using `xdg-open`.
pub(crate) unsafe fn print_preview_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let path_hint = app.tabs[idx].path.clone();
    let title = sanitize_print_job_title(path_hint.as_deref(), &app.tabs[idx].title);
    let pdf_bytes = export_ui::build_export_bytes(
        &text,
        path_hint.as_deref(),
        &title,
        app.theme,
        ExportKind::Pdf,
        app.mask_secrets,
    );
    preview_pdf_bytes(app, &title, &pdf_bytes);
}

/// Opens the GTK 3 Print dialog (`Ctrl+P`) for the active tab.
pub(crate) unsafe fn print_active_tab(app: &mut LinuxApp) {
    if PRINT_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let _guard = PrintGuard;

    let Some(idx) = app.active_index() else {
        return;
    };
    let target_view = app.tabs[idx].src_view;
    let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let path_hint = app.tabs[idx].path.clone();
    let title = sanitize_print_job_title(path_hint.as_deref(), &app.tabs[idx].title);
    let pdf_bytes = export_ui::build_export_bytes(
        &text,
        path_hint.as_deref(),
        &title,
        app.theme,
        ExportKind::Pdf,
        app.mask_secrets,
    );
    let (printers, default_printer) = discover_cups_printers();
    let target_printer = default_printer
        .clone()
        .or_else(|| printers.first().cloned());
    let summary = format_print_dialog_summary(
        &title,
        &printers,
        default_printer.as_deref(),
        pdf_bytes.len(),
    );

    let dlg = (app.gtk.gtk_dialog_new)();
    let dlg_title = cstr("Print Document (Ctrl+P)");
    (app.gtk.gtk_window_set_title)(dlg, dlg_title.as_ptr());
    (app.gtk.gtk_window_set_transient_for)(dlg, app.window);
    let area = (app.gtk.gtk_dialog_get_content_area)(dlg);
    let body_c = cstr(&summary);
    let lbl = (app.gtk.gtk_label_new)(body_c.as_ptr());
    (app.gtk.gtk_box_pack_start)(area, lbl, 1, 1, 12);

    if target_printer.is_some() {
        (app.gtk.gtk_dialog_add_button)(dlg, cstr("Print").as_ptr(), RESP_PRINT);
    }
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Print Preview").as_ptr(), RESP_PREVIEW);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Save PDF...").as_ptr(), RESP_SAVE_PDF);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Cancel").as_ptr(), RESP_CANCEL);
    (app.gtk.gtk_widget_show_all)(dlg);
    // `gtk_dialog_run` enforces modality; omit `destroy_with_parent` so `dlg` cannot be double-freed.
    let resp = (app.gtk.gtk_dialog_run)(dlg);
    (app.gtk.gtk_widget_destroy)(dlg);

    let still_active = app
        .active_index()
        .and_then(|i| app.tabs.get(i))
        .is_some_and(|t| t.src_view == target_view);
    if !still_active {
        return;
    }
    if resp == RESP_PRINT {
        let spec = PrintJobSpec {
            printer: target_printer,
            copies: 1,
            job_title: title,
            page_ranges: None,
        };
        match submit_pdf_to_cups(&spec, &pdf_bytes) {
            Ok(msg) | Err(msg) => set_status_notice(app, &msg),
        }
    } else if resp == RESP_PREVIEW {
        preview_pdf_bytes(app, &title, &pdf_bytes);
    } else if resp == RESP_SAVE_PDF {
        export_ui::export_active_tab(app, ExportKind::Pdf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lpstat_printers_sorts_dedups_and_extracts_default() {
        let e_out = "Office_Laser\n  HP_DeskJet \nOffice_Laser\n-bad-flag\n\n";
        let d_out = "system default destination: HP_DeskJet\n";
        let (printers, def) = parse_lpstat_printers(e_out, d_out);
        assert_eq!(printers, vec!["HP_DeskJet", "Office_Laser"]);
        assert_eq!(def.as_deref(), Some("HP_DeskJet"));

        let (empty, no_def) = parse_lpstat_printers("", "lpstat: error\n");
        assert!(empty.is_empty());
        assert_eq!(no_def, None);

        let (merged, added_def) =
            parse_lpstat_printers("Alpha\n", "system default destination: Beta\n");
        assert_eq!(merged, vec!["Alpha", "Beta"]);
        assert_eq!(added_def.as_deref(), Some("Beta"));
    }

    #[test]
    fn validate_page_ranges_accepts_valid_and_rejects_malformed() {
        assert_eq!(validate_page_ranges("   "), Ok(None));
        assert_eq!(
            validate_page_ranges("1, 3-5, 8"),
            Ok(Some("1,3-5,8".to_owned()))
        );
        assert!(validate_page_ranges("0").is_err());
        assert!(validate_page_ranges("5-2").is_err());
        assert!(validate_page_ranges("1-2;whoami").is_err());
        assert!(validate_page_ranges("-1").is_err());
    }

    #[test]
    fn sanitize_print_job_title_strips_controls_and_leading_dashes() {
        let s = sanitize_print_job_title;
        assert_eq!(
            s(Some("/home/user/notes/report.md"), "report.md*"),
            "report.md"
        );
        assert_eq!(s(None, "--evil\nname\r*"), "evilname");
        assert_eq!(s(None, "- - \n"), "NoteZero Document");
        assert_eq!(s(None, "   * "), "NoteZero Document");
    }

    #[test]
    fn build_lp_args_constructs_safe_argv_and_rejects_flag_injection() {
        let p = Path::new("/tmp/a.pdf");
        let spec = PrintJobSpec {
            printer: Some("HP_Laser".to_owned()),
            copies: 3,
            job_title: "Notes".to_owned(),
            page_ranges: Some("1-2,4".to_owned()),
        };
        let args = build_lp_args(&spec, p).expect("valid args");
        assert_eq!(
            args.join("|"),
            "-t|Notes|-n|3|-d|HP_Laser|-P|1-2,4|--|/tmp/a.pdf"
        );
        let mut bad = spec.clone();
        bad.printer = Some("-o evil=1".to_owned());
        assert!(build_lp_args(&bad, p).is_err());
        let mut clamp = PrintJobSpec {
            printer: None,
            page_ranges: None,
            ..spec
        };
        clamp.copies = 0;
        assert_eq!(build_lp_args(&clamp, p).expect("low")[3], "1");
        clamp.copies = 500;
        assert_eq!(build_lp_args(&clamp, p).expect("high")[3], "99");
    }

    #[test]
    fn issue_149_xdg_open_args_omits_double_dash_and_requires_absolute_path() {
        let args = build_xdg_open_args(Path::new("/tmp/nz-1.pdf")).expect("abs path");
        assert_eq!(args, ["/tmp/nz-1.pdf"]);
        assert!(!args.iter().any(|a| a == "--"));
        assert!(build_xdg_open_args(Path::new("--help")).is_err());
        assert!(build_xdg_open_args(Path::new("relative.pdf")).is_err());
        assert!(build_xdg_open_args(Path::new("")).is_err());
    }

    #[test]
    fn write_secure_print_pdf_and_summary_create_0600_temp_file() {
        assert!(write_secure_print_pdf(&[], "demo.md").is_err());
        let pdf = b"%PDF-1.4\n%%EOF\n";
        let path = write_secure_print_pdf(pdf, "demo.md").expect("temp pdf written");
        assert_eq!(std::fs::read(&path).expect("read temp pdf"), pdf);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).expect("m").permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = std::fs::remove_file(&path);
        let s = format_print_dialog_summary(
            "demo.md",
            &["HP_Laser".to_owned()],
            Some("HP_Laser"),
            2048,
        );
        assert!(s.contains("demo.md") && s.contains("HP_Laser") && s.contains("2.0 KB"));
    }
}
