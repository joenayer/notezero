//! Platform-independent CLI argument contract for NoteZero.
//!
//! Keeps flag parsing, validation, and help/version text in `src/core/` so every
//! CLI and Windows Notepad-compatible launch flag is 100% unit-testable on Linux CI.

use crate::core::design_tokens::SemanticPalette;
use crate::core::encoding::Encoding;
use crate::core::settings::ThemeMode;

/// Parsed GUI launch options passed to the native GUI shell (Windows or Linux).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GuiLaunchArgs {
    pub files: Vec<String>,
    pub force_encoding: Option<Encoding>,
    pub benchmark_exit: bool,
    pub theme_override: Option<ThemeMode>,
    pub new_window: bool,
    pub portable: bool,
}

/// Top-level CLI command resolved from `std::env::args().skip(1)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Version,
    Help,
    ExportHtml {
        input: String,
        output: String,
        theme: ThemeMode,
    },
    FindInFiles {
        root: String,
        query: String,
        include: String,
        exclude: String,
        case_sensitive: bool,
        whole_word: bool,
        regex: bool,
        extended: bool,
    },
    McpServer,
    LaunchGui(GuiLaunchArgs),
    Error(String),
}

/// Formats the canonical `--version` output line.
pub fn version_line() -> String {
    format!("notezero {}", env!("CARGO_PKG_VERSION"))
}

/// Formats concise `--help` usage covering both native Windows GUI and headless CLI modes.
pub fn help_text() -> String {
    format!(
        "{ver} — Native Windows 11 & Linux Notepad + 19-Format Universal File Reader\n\
         \n\
         USAGE:\n\
           notezero [OPTIONS] [FILES...]\n\
           notezero --export-html <INPUT> <OUTPUT> [--dark | --theme <light|dark|paper>]\n\
         \n\
         OPTIONS:\n\
           -V, --version                 Print version and exit\n\
           -h, --help, /?                Print this help message and exit\n\
           -n, --new-window              Open a separate window instead of reusing the running instance\n\
           --portable                    Store settings & session next to the executable (zero registry)\n\
           --export-html <IN> <OUT>      Export any supported file to standalone offline HTML5\n\
           --find-in-files <DIR> <Q>     Search folder recursively (options: --include --exclude --case --regex --extended --whole-word)\n\
           --mcp                         Run headless stdio JSON-RPC 2.0 MCP server for AI coding agents\n\
           --dark                        Use Dark Mica palette with --export-html\n\
           --theme <system|light|dark|paper>\n\
                                         Override theme palette for GUI launch or --export-html\n\
           /A                            Open files as Windows-1252 ANSI (Notepad parity)\n\
           /W                            Open files as UTF-16 LE (Notepad parity)\n\
           --benchmark-exit              Exit immediately after first paint (startup benchmark)\n\
           --                            Treat all remaining arguments as file paths",
        ver = version_line()
    )
}

/// Maps a CLI `ThemeMode` to its concrete `SemanticPalette` for offline HTML export.
pub fn export_palette_for_theme(theme: ThemeMode) -> SemanticPalette {
    match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    }
}

/// Parses command-line arguments (excluding argv[0]) into a typed `CliCommand`.
pub fn parse_cli_args(args: &[String]) -> CliCommand {
    // Pass 1: check immediate info commands before `--` separator.
    for arg in args {
        if arg == "--" {
            break;
        }
        if arg == "--version" || arg == "-V" {
            return CliCommand::Version;
        }
        if arg == "--mcp" {
            return CliCommand::McpServer;
        }
        if arg == "--help" || arg == "-h" || arg == "/?" {
            return CliCommand::Help;
        }
    }

    // Pass 2: check headless `--export-html <input> <output> [--dark | --theme <val>]`.
    if let Some(pos) = args.iter().position(|a| a == "--export-html") {
        let Some(input) = args.get(pos + 1).filter(|s| !s.is_empty()) else {
            return CliCommand::Error("Missing <input> path for --export-html".to_string());
        };
        let Some(output) = args.get(pos + 2).filter(|s| !s.is_empty()) else {
            return CliCommand::Error("Missing <output> path for --export-html".to_string());
        };
        let mut theme = ThemeMode::Light;
        let mut i = 0;
        while i < args.len() {
            if i == pos {
                i += 3;
                continue;
            }
            let a = &args[i];
            if a == "--dark" {
                theme = ThemeMode::Dark;
            } else if a == "--theme" {
                let Some(val) = args.get(i + 1) else {
                    return CliCommand::Error("Missing value for --theme".to_string());
                };
                theme = ThemeMode::from_config(val);
                i += 1;
            } else if let Some(val) = a.strip_prefix("--theme=") {
                theme = ThemeMode::from_config(val);
            }
            i += 1;
        }
        return CliCommand::ExportHtml {
            input: input.clone(),
            output: output.clone(),
            theme,
        };
    }

    // Pass 2b: check headless `--find-in-files <dir> <query> [--include ...] [--exclude ...]`.
    if let Some(pos) = args.iter().position(|a| a == "--find-in-files") {
        let Some(root) = args.get(pos + 1).filter(|s| !s.is_empty()) else {
            return CliCommand::Error("Missing <dir> path for --find-in-files".to_string());
        };
        let Some(query) = args.get(pos + 2).filter(|s| !s.is_empty()) else {
            return CliCommand::Error("Missing <query> for --find-in-files".to_string());
        };
        let (mut include, mut exclude) = (String::new(), String::new());
        let (mut case_sensitive, mut whole_word, mut regex, mut extended) =
            (false, false, false, false);
        let mut i = 0;
        while i < args.len() {
            if i == pos {
                i += 3;
                continue;
            }
            match args[i].as_str() {
                "--include" => {
                    let Some(v) = args.get(i + 1) else {
                        return CliCommand::Error("Missing value for --include".to_string());
                    };
                    include = v.clone();
                    i += 1;
                }
                "--exclude" => {
                    let Some(v) = args.get(i + 1) else {
                        return CliCommand::Error("Missing value for --exclude".to_string());
                    };
                    exclude = v.clone();
                    i += 1;
                }
                "--case" => case_sensitive = true,
                "--whole-word" => whole_word = true,
                "--regex" => regex = true,
                "--extended" => extended = true,
                _ => {}
            }
            i += 1;
        }
        return CliCommand::FindInFiles {
            root: root.clone(),
            query: query.clone(),
            include,
            exclude,
            case_sensitive,
            whole_word,
            regex,
            extended,
        };
    }

    // Pass 3: GUI launch flags + positional files.
    let mut opts = GuiLaunchArgs::default();
    let mut i = 0;
    let mut literal_only = false;
    while i < args.len() {
        let arg = &args[i];
        if literal_only {
            opts.files.push(arg.clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            literal_only = true;
            i += 1;
            continue;
        }
        let upper = arg.to_ascii_uppercase();
        if upper == "/A" {
            opts.force_encoding = Some(Encoding::Ansi);
        } else if upper == "/W" {
            opts.force_encoding = Some(Encoding::Utf16Le);
        } else if arg == "--benchmark-exit" {
            opts.benchmark_exit = true;
        } else if arg == "--new-window" || arg == "-n" {
            opts.new_window = true;
        } else if arg == "--portable" {
            opts.portable = true;
        } else if arg == "--theme" {
            let Some(val) = args.get(i + 1) else {
                return CliCommand::Error("Missing value for --theme".to_string());
            };
            opts.theme_override = Some(ThemeMode::from_config(val));
            i += 1;
        } else if let Some(val) = arg.strip_prefix("--theme=") {
            opts.theme_override = Some(ThemeMode::from_config(val));
        } else if !arg.starts_with('-') {
            opts.files.push(arg.clone());
        }
        i += 1;
    }

    CliCommand::LaunchGui(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_new_window_and_portable_flags() {
        let args: Vec<String> = vec![
            "--new-window".into(),
            "--portable".into(),
            "notes.md".into(),
        ];
        match parse_cli_args(&args) {
            CliCommand::LaunchGui(g) => {
                assert!(g.new_window);
                assert!(g.portable);
                assert_eq!(g.files, vec!["notes.md"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        let short: Vec<String> = vec!["-n".into(), "a.txt".into()];
        match parse_cli_args(&short) {
            CliCommand::LaunchGui(g) => {
                assert!(g.new_window);
                assert!(!g.portable);
                assert_eq!(g.files, vec!["a.txt"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
