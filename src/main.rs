//! FerritePad entry point: native Win32 GUI on Windows + cross-platform CLI `--export-html`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win32;

use std::path::Path;
use std::process::ExitCode;

use ferritepad::core::encoding::{Encoding, decode_bytes};
use ferritepad::core::reader::{export_html, parse_document};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = try_run_cli(&args) {
        return code;
    }

    #[cfg(windows)]
    {
        let opts = parse_win_launch_options(&args);
        let rc = win32::run(opts);
        if rc == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }

    #[cfg(not(windows))]
    {
        eprintln!(
            "FerritePad GUI runs natively on Windows.\n\
             CLI usage (Linux/Windows):\n  ferritepad --export-html <input> <output> [--dark]"
        );
        ExitCode::SUCCESS
    }
}

fn try_run_cli(args: &[String]) -> Option<ExitCode> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--export-html" {
            let Some(in_path) = args.get(i + 1) else {
                eprintln!("Missing <input> path for --export-html");
                return Some(ExitCode::FAILURE);
            };
            let Some(out_path) = args.get(i + 2) else {
                eprintln!("Missing <output> path for --export-html");
                return Some(ExitCode::FAILURE);
            };
            let dark = args.iter().any(|a| a == "--dark");
            let bytes = match std::fs::read(in_path) {
                Ok(b) => b,
                Err(err) => {
                    eprintln!("Failed to read {in_path}: {err}");
                    return Some(ExitCode::FAILURE);
                }
            };
            let decoded = decode_bytes(&bytes);
            let doc = parse_document(&decoded.text, Some(in_path));
            let title = Path::new(in_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("FerritePad Document");
            let html = export_html(&doc, title, dark);
            if let Err(err) = std::fs::write(out_path, html) {
                eprintln!("Failed to write {out_path}: {err}");
                return Some(ExitCode::FAILURE);
            }
            return Some(ExitCode::SUCCESS);
        }
        i += 1;
    }
    None
}

#[cfg(windows)]
fn parse_win_launch_options(args: &[String]) -> win32::LaunchOptions {
    let mut opts = win32::LaunchOptions::default();
    for arg in args {
        let upper = arg.to_ascii_uppercase();
        if upper == "/A" {
            opts.force_encoding = Some(Encoding::Ansi);
        } else if upper == "/W" {
            opts.force_encoding = Some(Encoding::Utf16Le);
        } else if arg == "--benchmark-exit" {
            opts.benchmark_exit = true;
        } else if !arg.starts_with('-') {
            opts.files.push(arg.clone());
        }
    }
    opts
}

#[cfg(not(windows))]
fn _keep_encoding_import(_: Encoding) {}
