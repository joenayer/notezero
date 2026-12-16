//! NoteZero entry point: native Win32 GUI on Windows, native GTK 3 GUI on Linux, + cross-platform CLI.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

use std::path::Path;
use std::process::ExitCode;

use notezero::core::cli::{
    export_palette_for_theme, help_text, parse_cli_args, version_line, CliCommand,
};
use notezero::core::encoding::decode_bytes;
use notezero::core::reader::{export_html_with_palette, parse_document};

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_cli_args(&args) {
        CliCommand::Version => {
            attach_parent_console();
            println!("{}", version_line());
            ExitCode::SUCCESS
        }
        CliCommand::Help => {
            attach_parent_console();
            println!("{}", help_text());
            ExitCode::SUCCESS
        }
        CliCommand::Error(msg) => {
            attach_parent_console();
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
        CliCommand::ExportHtml {
            input,
            output,
            theme,
        } => {
            attach_parent_console();
            run_export_html(&input, &output, theme)
        }
        CliCommand::LaunchGui(gui_args) => {
            #[cfg(windows)]
            {
                let opts = win32::LaunchOptions {
                    files: gui_args.files,
                    force_encoding: gui_args.force_encoding,
                    benchmark_exit: gui_args.benchmark_exit,
                    theme_override: gui_args.theme_override,
                    new_window: gui_args.new_window,
                    portable: gui_args.portable,
                };
                if win32::run(opts) == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            #[cfg(target_os = "linux")]
            {
                if linux::run(gui_args) == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            #[cfg(not(any(windows, target_os = "linux")))]
            {
                let _ = gui_args;
                eprintln!("{}", help_text());
                ExitCode::SUCCESS
            }
        }
    }
}

fn run_export_html(
    in_path: &str,
    out_path: &str,
    theme: notezero::core::settings::ThemeMode,
) -> ExitCode {
    let bytes = match std::fs::read(in_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Failed to read {in_path}: {err}");
            return ExitCode::FAILURE;
        }
    };
    let decoded = decode_bytes(&bytes);
    let doc = parse_document(&decoded.text, Some(in_path));
    let title = Path::new(in_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("NoteZero Document");
    let palette = export_palette_for_theme(theme);
    let html = export_html_with_palette(&doc, title, &palette);
    if let Err(err) = std::fs::write(out_path, html) {
        eprintln!("Failed to write {out_path}: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
