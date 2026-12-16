//! Contract tests for NoteZero's platform-independent CLI argument parser (`src/core/cli.rs`).

use notezero::core::cli::{
    export_palette_for_theme, help_text, parse_cli_args, version_line, CliCommand, GuiLaunchArgs,
};
use notezero::core::design_tokens::SemanticPalette;
use notezero::core::encoding::Encoding;
use notezero::core::settings::ThemeMode;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn cli_version_and_help_flags_resolve_cleanly() {
    assert_eq!(parse_cli_args(&args(&["--version"])), CliCommand::Version);
    assert_eq!(parse_cli_args(&args(&["-V"])), CliCommand::Version);
    assert_eq!(parse_cli_args(&args(&["--help"])), CliCommand::Help);
    assert_eq!(parse_cli_args(&args(&["-h"])), CliCommand::Help);
    assert_eq!(parse_cli_args(&args(&["/?"])), CliCommand::Help);

    assert_eq!(
        version_line(),
        format!("notezero {}", env!("CARGO_PKG_VERSION"))
    );
    let help = help_text();
    assert!(help.contains("--export-html"));
    assert!(help.contains("--benchmark-exit"));
    assert!(help.contains("/A"));
    assert!(help.contains("/W"));
}

#[test]
fn cli_export_html_supports_light_dark_warm_and_rejects_missing_paths() {
    assert_eq!(
        parse_cli_args(&args(&["--export-html", "a.md", "a.html"])),
        CliCommand::ExportHtml {
            input: "a.md".to_string(),
            output: "a.html".to_string(),
            theme: ThemeMode::Light,
        }
    );
    assert_eq!(
        parse_cli_args(&args(&["--export-html", "a.md", "a.html", "--dark"])),
        CliCommand::ExportHtml {
            input: "a.md".to_string(),
            output: "a.html".to_string(),
            theme: ThemeMode::Dark,
        }
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--export-html",
            "a.md",
            "a.html",
            "--theme",
            "paper"
        ])),
        CliCommand::ExportHtml {
            input: "a.md".to_string(),
            output: "a.html".to_string(),
            theme: ThemeMode::Paper,
        }
    );
    assert_eq!(
        export_palette_for_theme(ThemeMode::Paper),
        SemanticPalette::warm_paper()
    );
    assert_eq!(
        export_palette_for_theme(ThemeMode::Dark),
        SemanticPalette::dark_mica()
    );

    assert!(matches!(
        parse_cli_args(&args(&["--export-html"])),
        CliCommand::Error(_)
    ));
    assert!(matches!(
        parse_cli_args(&args(&["--export-html", "a.md"])),
        CliCommand::Error(_)
    ));
    assert!(matches!(
        parse_cli_args(&args(&["--export-html", "a.md", "a.html", "--theme"])),
        CliCommand::Error(_)
    ));
}

#[test]
fn cli_gui_launch_parses_notepad_flags_theme_and_double_dash_literals() {
    assert_eq!(
        parse_cli_args(&args(&[
            "/a",
            "--benchmark-exit",
            "--theme=dark",
            "notes.md",
            "--",
            "--version",
            "-weird.txt"
        ])),
        CliCommand::LaunchGui(GuiLaunchArgs {
            files: vec![
                "notes.md".to_string(),
                "--version".to_string(),
                "-weird.txt".to_string(),
            ],
            force_encoding: Some(Encoding::Ansi),
            benchmark_exit: true,
            theme_override: Some(ThemeMode::Dark),
            new_window: false,
            portable: false,
        })
    );
    assert_eq!(
        parse_cli_args(&args(&["/W", "--theme", "paper", "doc.txt"])),
        CliCommand::LaunchGui(GuiLaunchArgs {
            files: vec!["doc.txt".to_string()],
            force_encoding: Some(Encoding::Utf16Le),
            benchmark_exit: false,
            theme_override: Some(ThemeMode::Paper),
            new_window: false,
            portable: false,
        })
    );
    assert!(matches!(
        parse_cli_args(&args(&["--theme"])),
        CliCommand::Error(_)
    ));
}
