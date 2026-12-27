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

#[test]
fn cli_find_in_files_parses_dir_query_filters_and_search_modes() {
    let cmd = parse_cli_args(&args(&[
        "--find-in-files",
        "src",
        "needle",
        "--include",
        "*.rs,*.md",
        "--exclude",
        "target",
        "--case",
        "--whole-word",
        "--regex",
    ]));
    assert_eq!(
        cmd,
        CliCommand::FindInFiles {
            root: "src".to_string(),
            query: "needle".to_string(),
            include: "*.rs,*.md".to_string(),
            exclude: "target".to_string(),
            case_sensitive: true,
            whole_word: true,
            regex: true,
            extended: false,
        }
    );

    assert!(matches!(
        parse_cli_args(&args(&["--find-in-files", "src"])),
        CliCommand::Error(_)
    ));
    assert!(matches!(
        parse_cli_args(&args(&["--find-in-files", "src", "q", "--include"])),
        CliCommand::Error(_)
    ));
    assert_eq!(
        parse_cli_args(&args(&["--mcp"])),
        CliCommand::McpServer {
            read_roots: vec![],
            write_roots: vec![],
        }
    );
}

#[test]
fn issue_80_cli_find_in_files_and_sibling_path_flags_fail_loudly_on_invalid_roots() {
    use std::process::{Command, Stdio};

    let bin = env!("CARGO_BIN_EXE_notezero");
    let base = std::env::temp_dir().join(format!("notezero_issue80_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    // 1. Non-existent directory must exit non-zero with stderr diagnostic (never "0 matches").
    let missing = base.join("does_not_exist");
    let out = Command::new(bin)
        .args(["--find-in-files", missing.to_str().unwrap(), "needle"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "expected non-zero exit for missing dir, got {:?}",
        out.status
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.trim().is_empty() && !stderr.contains("0 matches"),
        "expected diagnostic on stderr, got: {stderr:?}"
    );

    // 2. Regular file passed as root directory must exit non-zero.
    let file_path = base.join("plain.txt");
    std::fs::write(&file_path, "needle\n").unwrap();
    let out = Command::new(bin)
        .args(["--find-in-files", file_path.to_str().unwrap(), "needle"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "expected non-zero exit when root is a file"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not a directory"),
        "expected 'not a directory' on stderr, got: {stderr:?}"
    );

    // 3. Valid empty directory still exits 0 with 0 matches.
    let empty_dir = base.join("empty_ok");
    std::fs::create_dir_all(&empty_dir).unwrap();
    let out = Command::new(bin)
        .args(["--find-in-files", empty_dir.to_str().unwrap(), "needle"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "valid empty dir must exit 0, stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("0 matches"));

    // 4. Sibling CLI path-taking flags: --export-html on missing input and --mcp --read-root on missing dir.
    let out_html = base.join("out.html");
    let out = Command::new(bin)
        .args([
            "--export-html",
            missing.to_str().unwrap(),
            out_html.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());

    let out = Command::new(bin)
        .args(["--mcp", "--read-root", missing.to_str().unwrap()])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());

    // 5. MCP tool notezero_find_in_files must return isError on missing root or file root.
    let jail = notezero::core::mcp_jail::McpPathJail::unrestricted();
    let req = format!(
        r#"{{"jsonrpc":"2.0","id":80,"method":"tools/call","params":{{"name":"notezero_find_in_files","arguments":{{"root":"{}","query":"needle"}}}}}}"#,
        missing.to_string_lossy().replace('\\', "\\\\")
    );
    let resp = notezero::core::mcp_server::handle_jsonrpc_line_with_jail(&req, &jail).unwrap();
    assert!(
        resp.contains("\"isError\":true"),
        "expected MCP isError for missing root, got: {resp}"
    );

    // 6. Unreadable directory (chmod 000 on non-root Unix) must fail loudly for both --find-in-files and --mcp --read-root.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let unreadable = base.join("unreadable_000");
        std::fs::create_dir_all(&unreadable).unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();

        // Only assert permission denial when the OS actually denies read_dir on mode 000
        // (Docker CI containers running as root/CAP_DAC_OVERRIDE bypass mode 000).
        if std::fs::read_dir(&unreadable).is_err() {
            let out_fif = Command::new(bin)
                .args(["--find-in-files", unreadable.to_str().unwrap(), "needle"])
                .output()
                .unwrap();
            let out_mcp = Command::new(bin)
                .args(["--mcp", "--read-root", unreadable.to_str().unwrap()])
                .stdin(Stdio::null())
                .output()
                .unwrap();

            // Restore permissions before asserting so cleanup always succeeds even on failure.
            let _ = std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o755));

            assert!(
                !out_fif.status.success(),
                "expected non-zero exit for unreadable dir in --find-in-files"
            );
            let fif_err = String::from_utf8_lossy(&out_fif.stderr);
            assert!(
                !fif_err.trim().is_empty() && !fif_err.contains("0 matches"),
                "expected permission diagnostic on stderr, got: {fif_err:?}"
            );
            assert!(
                !out_mcp.status.success(),
                "expected non-zero exit for unreadable dir in --mcp --read-root"
            );
        } else {
            let _ = std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o755));
        }
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn issue_199_cli_and_mcp_find_in_files_reject_invalid_regex() {
    use std::process::Command;
    let bin = env!("CARGO_BIN_EXE_notezero");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "notezero_issue_199_regex_{}_{}",
        std::process::id(),
        unique
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("sample.txt"), "hello [unclosed world\n").unwrap();

    // 1. CLI --find-in-files with --regex and an invalid regex must exit non-zero and report error.
    let out = Command::new(bin)
        .args([
            "--find-in-files",
            base.to_str().unwrap(),
            "[unclosed",
            "--regex",
        ])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "expected non-zero exit for invalid regex, stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Invalid regular expression"),
        "expected 'Invalid regular expression' on stderr, got: {stderr:?}"
    );
    assert!(
        !stderr.contains("0 matches"),
        "must not report '0 matches' for invalid regex, got: {stderr:?}"
    );

    // 2. CLI --find-in-files without --regex treats '[unclosed' literally and succeeds.
    let literal = Command::new(bin)
        .args(["--find-in-files", base.to_str().unwrap(), "[unclosed"])
        .output()
        .unwrap();
    assert!(
        literal.status.success(),
        "literal search must exit 0, stderr: {}",
        String::from_utf8_lossy(&literal.stderr)
    );
    assert!(String::from_utf8_lossy(&literal.stdout).contains("sample.txt:1:7:"));

    // 3. MCP tool notezero_search_files with regex=true and invalid pattern must return isError.
    let jail = notezero::core::mcp_jail::McpPathJail::unrestricted();
    let req = format!(
        r#"{{"jsonrpc":"2.0","id":199,"method":"tools/call","params":{{"name":"notezero_search_files","arguments":{{"root":"{}","query":"[unclosed","regex":true}}}}}}"#,
        base.to_string_lossy().replace('\\', "\\\\")
    );
    let resp = notezero::core::mcp_server::handle_jsonrpc_line_with_jail(&req, &jail).unwrap();
    assert!(
        resp.contains("\"isError\":true") && resp.contains("Invalid regular expression"),
        "expected MCP isError with 'Invalid regular expression', got: {resp}"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn issue_201_cli_rejects_option_flags_as_positional_args() {
    use std::process::Command;

    // 1. Unit-level parser checks: --export-html / --export-pdf / --find-in-files / --mcp
    // must reject `--*` option flags when a positional path/query/value is omitted.
    assert_eq!(
        parse_cli_args(&args(&["--export-html", "rich.md", "--dark"])),
        CliCommand::Error("Missing <output> path for --export-html".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--export-html", "--dark", "out.html"])),
        CliCommand::Error("Missing <input> path for --export-html".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--export-html",
            "a.md",
            "a.html",
            "--theme",
            "--dark"
        ])),
        CliCommand::Error("Missing value for --theme".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--export-pdf", "rich.md", "--dark"])),
        CliCommand::Error("Missing <output> path for --export-pdf".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--export-pdf", "--dark", "out.pdf"])),
        CliCommand::Error("Missing <input> path for --export-pdf".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--find-in-files", "src", "--regex"])),
        CliCommand::Error("Missing <query> for --find-in-files".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--find-in-files", "--regex", "needle"])),
        CliCommand::Error("Missing <dir> path for --find-in-files".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--find-in-files",
            "src",
            "needle",
            "--include",
            "--case"
        ])),
        CliCommand::Error("Missing value for --include".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--find-in-files",
            "src",
            "needle",
            "--exclude",
            "--regex"
        ])),
        CliCommand::Error("Missing value for --exclude".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--mcp", "--read-root", "--write-root", "/tmp"])),
        CliCommand::Error("Missing directory path for --read-root".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--mcp", "--write-root", "--read-root", "/tmp"])),
        CliCommand::Error("Missing directory path for --write-root".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--theme", "--portable"])),
        CliCommand::Error("Missing value for --theme".to_string())
    );
    assert_eq!(
        parse_cli_args(&args(&["--theme="])),
        CliCommand::Error("Missing value for --theme".to_string())
    );

    // 2. Explicit `--` separator still allows literal `--*` filenames/queries intentionally.
    assert_eq!(
        parse_cli_args(&args(&["--export-html", "rich.md", "--", "--dark"])),
        CliCommand::ExportHtml {
            input: "rich.md".to_string(),
            output: "--dark".to_string(),
            theme: ThemeMode::Light,
        }
    );
    assert_eq!(
        parse_cli_args(&args(&["--export-pdf", "--", "--in.pdf", "--out.pdf"])),
        CliCommand::ExportPdf {
            input: "--in.pdf".to_string(),
            output: "--out.pdf".to_string(),
        }
    );
    assert_eq!(
        parse_cli_args(&args(&["--", "--export-html"])),
        CliCommand::LaunchGui(GuiLaunchArgs {
            files: vec!["--export-html".to_string()],
            ..GuiLaunchArgs::default()
        })
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--dark",
            "--export-html",
            "rich.md",
            "--",
            "--out.html"
        ])),
        CliCommand::ExportHtml {
            input: "rich.md".to_string(),
            output: "--out.html".to_string(),
            theme: ThemeMode::Dark,
        }
    );
    assert_eq!(
        parse_cli_args(&args(&[
            "--case",
            "--find-in-files",
            "src",
            "--",
            "--regex"
        ])),
        CliCommand::FindInFiles {
            root: "src".to_string(),
            query: "--regex".to_string(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: true,
            whole_word: false,
            regex: false,
            extended: false,
        }
    );

    // 3. End-to-end CLI check: `notezero --export-html rich.md --dark` must exit non-zero
    // and must NOT create a literal `--dark` file in CWD.
    let bin = env!("CARGO_BIN_EXE_notezero");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "notezero_issue_201_cli_{}_{}",
        std::process::id(),
        unique
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let rich_md = base.join("rich.md");
    std::fs::write(&rich_md, "# Hello\n\nWorld\n").unwrap();

    let out = Command::new(bin)
        .current_dir(&base)
        .args(["--export-html", rich_md.to_str().unwrap(), "--dark"])
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "expected non-zero exit when <output> is omitted before --dark"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Missing <output> path for --export-html"),
        "expected Missing <output> diagnostic, got: {stderr:?}"
    );
    assert!(
        !base.join("--dark").exists(),
        "must not silently create literal '--dark' file in CWD"
    );

    let _ = std::fs::remove_dir_all(&base);
}
