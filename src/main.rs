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
use notezero::core::reader::{export_html_with_palette, export_pdf_with_base, parse_document};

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
        CliCommand::ExportPdf { input, output } => {
            attach_parent_console();
            run_export_pdf(&input, &output)
        }
        CliCommand::FindInFiles {
            root,
            query,
            include,
            exclude,
            case_sensitive,
            whole_word,
            regex,
            extended,
        } => {
            attach_parent_console();
            let mut opts = notezero::core::find_in_files::FindInFilesOptions::new(
                std::path::PathBuf::from(&root),
                &query,
            );
            opts.include_globs = include;
            opts.exclude_globs = exclude;
            opts.search_opts.case_sensitive = case_sensitive;
            opts.search_opts.whole_word = whole_word;
            opts.mode = if regex {
                notezero::core::search::SearchMode::Regex
            } else if extended {
                notezero::core::search::SearchMode::Extended
            } else {
                notezero::core::search::SearchMode::Normal
            };
            run_find_in_files(&opts)
        }
        CliCommand::Completions(shell) => {
            attach_parent_console();
            print!(
                "{}",
                notezero::core::command_spec::generate_completions(shell)
            );
            ExitCode::SUCCESS
        }
        CliCommand::McpServer {
            read_roots,
            write_roots,
        } => run_mcp_stdio(&read_roots, &write_roots),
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

fn load_document_for_export(in_path: &str) -> Result<notezero::core::reader::Document, ExitCode> {
    let bytes = match std::fs::read(in_path) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("Failed to read {in_path}: {err}");
            return Err(ExitCode::FAILURE);
        }
    };
    let text = match notezero::core::onenote::try_extract_onenote(Some(in_path), &bytes) {
        Some(Ok(md)) => md,
        Some(Err(err)) => {
            eprintln!("Failed to parse OneNote file {in_path}: {err}");
            return Err(ExitCode::FAILURE);
        }
        None => decode_bytes(&bytes).text,
    };
    Ok(parse_document(&text, Some(in_path)))
}

fn export_title_for_path(in_path: &str) -> &str {
    Path::new(in_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("NoteZero Document")
}

fn run_export_html(
    in_path: &str,
    out_path: &str,
    theme: notezero::core::settings::ThemeMode,
) -> ExitCode {
    let Ok(doc) = load_document_for_export(in_path) else {
        return ExitCode::FAILURE;
    };
    let palette = export_palette_for_theme(theme);
    let html = export_html_with_palette(&doc, export_title_for_path(in_path), &palette);
    if let Err(err) =
        notezero::core::mcp_jail::atomic_write_export_file(Path::new(out_path), html.as_bytes())
    {
        eprintln!("Failed to write {out_path}: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run_export_pdf(in_path: &str, out_path: &str) -> ExitCode {
    let Ok(doc) = load_document_for_export(in_path) else {
        return ExitCode::FAILURE;
    };
    let pdf = export_pdf_with_base(&doc, export_title_for_path(in_path), Some(in_path));
    if let Err(err) = notezero::core::mcp_jail::atomic_write_export_file(Path::new(out_path), &pdf)
    {
        eprintln!("Failed to write {out_path}: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run_find_in_files(opts: &notezero::core::find_in_files::FindInFilesOptions) -> ExitCode {
    if let Err(err) = notezero::core::find_in_files::validate_search_root(&opts.root) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = notezero::core::find_in_files::validate_search_query(opts) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    let summary = notezero::core::find_in_files::search_directory(opts, &[]);
    for m in &summary.matches {
        println!(
            "{}:{}:{}: {}",
            m.rel_path, m.line_1based, m.col_1based, m.line_text
        );
    }
    eprintln!(
        "{} matches in {} files ({} searched{})",
        summary.matches.len(),
        summary.files_matched,
        summary.files_searched,
        if summary.truncated { ", truncated" } else { "" }
    );
    ExitCode::SUCCESS
}

fn run_mcp_stdio(read_roots: &[String], write_roots: &[String]) -> ExitCode {
    use std::io::{BufRead, Write};
    let jail = match notezero::core::mcp_jail::McpPathJail::from_roots(read_roots, write_roots) {
        Ok(j) => j,
        Err(e) => {
            attach_parent_console();
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if let Some(resp) = notezero::core::mcp_server::handle_jsonrpc_line_with_jail(&line, &jail)
        {
            if writeln!(out, "{resp}").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
    ExitCode::SUCCESS
}
