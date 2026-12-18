//! Integration tests for Craft-inspired Waves 1 & 2:
//! - Single CommandSpec registry & zero-dep shell completions (`--completions powershell|bash|zsh`)
//! - Craft-compatible MCP path jail (`--read-root`/`--write-root` + `--automation-*` aliases)
//! - Folder-as-notebook ordering (`_order.txt` and `notebook.toml`)
//! - `[[WikiLinks]]` parsing/resolution, lightweight backlinks, YAML frontmatter pills,
//!   and workspace `#tag` / open `todo:` PKM rollup.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use notezero::core::cli::{help_text, parse_cli_args, CliCommand};
use notezero::core::command_spec::{
    generate_completions, CompletionShell, CLI_FLAG_SPECS, MCP_TOOL_SPECS,
};
use notezero::core::mcp_jail::McpPathJail;
use notezero::core::mcp_server::{handle_jsonrpc_line_with_jail, MCP_TOOL_NAMES};
use notezero::core::reader::{parse_document, DocBlock};
use notezero::core::wikilinks::{
    find_backlinks, parse_wikilink_at, resolve_wikilink, scan_workspace_pkm_index,
    split_frontmatter_pills, WIKILINK_SCHEME,
};
use notezero::core::workspace::WorkspaceTree;

fn mk_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("nz_craft_{tag}_{}_{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn command_spec_registry_drives_help_completions_and_mcp_names() {
    let help = help_text();
    for spec in CLI_FLAG_SPECS {
        assert!(
            help.contains(spec.long),
            "CLI --help missing registered flag {}",
            spec.long
        );
    }
    // Single source of truth between MCP_TOOL_SPECS and MCP_TOOL_NAMES
    let spec_names: Vec<&str> = MCP_TOOL_SPECS.iter().map(|s| s.name).collect();
    assert_eq!(spec_names.as_slice(), MCP_TOOL_NAMES);

    // Completions parse & generate valid scripts for PowerShell, Bash, and Zsh
    let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_cli_args(&args(&["--completions", "powershell"])),
        CliCommand::Completions(CompletionShell::PowerShell)
    );
    assert_eq!(
        parse_cli_args(&args(&["--completions=bash"])),
        CliCommand::Completions(CompletionShell::Bash)
    );
    assert_eq!(
        parse_cli_args(&args(&["--completions", "zsh"])),
        CliCommand::Completions(CompletionShell::Zsh)
    );
    assert!(matches!(
        parse_cli_args(&args(&["--completions", "fish"])),
        CliCommand::Error(_)
    ));

    let ps = generate_completions(CompletionShell::PowerShell);
    assert!(ps.contains("Register-ArgumentCompleter") && ps.contains("--automation-read-root"));
    let bash = generate_completions(CompletionShell::Bash);
    assert!(bash.contains("complete -F _notezero_completions notezero") && bash.contains("--mcp"));
    let zsh = generate_completions(CompletionShell::Zsh);
    assert!(zsh.contains("#compdef notezero") && zsh.contains("--completions"));
    for short_flag in ["-V", "-h", "-n"] {
        assert!(
            zsh.contains(short_flag),
            "Zsh completions missing short flag {short_flag}"
        );
    }
    for fif_flag in [
        "--include",
        "--exclude",
        "--case",
        "--whole-word",
        "--regex",
        "--extended",
    ] {
        assert!(
            zsh.contains(fif_flag),
            "Zsh completions missing --find-in-files sub-flag {fif_flag}"
        );
        assert!(
            bash.contains(fif_flag),
            "Bash completions missing --find-in-files sub-flag {fif_flag}"
        );
        assert!(
            ps.contains(fif_flag),
            "PowerShell completions missing --find-in-files sub-flag {fif_flag}"
        );
    }
}

#[test]
fn mcp_path_jail_supports_craft_aliases_and_blocks_escapes() {
    let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_cli_args(&args(&[
            "--mcp",
            "--automation-read-root",
            "/tmp/a",
            "--automation-write-root=/tmp/b",
        ])),
        CliCommand::McpServer {
            read_roots: vec!["/tmp/a".to_string()],
            write_roots: vec!["/tmp/b".to_string()],
        }
    );

    let root = mk_temp_dir("jail");
    let allowed = root.join("allowed");
    let outside = root.join("outside");
    let _ = fs::create_dir_all(&allowed);
    let _ = fs::create_dir_all(&outside);
    let ok_file = allowed.join("note.md");
    let secret_file = outside.join("secret.md");
    let _ = fs::write(&ok_file, "hello world\n");
    let _ = fs::write(&secret_file, "top secret\n");

    let ro_jail = McpPathJail::from_roots(&[allowed.to_string_lossy().into_owned()], &[])
        .expect("valid read root");

    // Inside read root succeeds
    let req_ok = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"notezero_read_file","arguments":{{"path":"{}"}}}}}}"#,
        ok_file.to_string_lossy().replace('\\', "\\\\")
    );
    let resp_ok = handle_jsonrpc_line_with_jail(&req_ok, &ro_jail).unwrap_or_default();
    assert!(resp_ok.contains("hello world"));
    assert!(resp_ok.contains(r#""isError":false"#));

    // Outside read root is blocked
    let req_bad = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"notezero_read_file","arguments":{{"path":"{}"}}}}}}"#,
        secret_file.to_string_lossy().replace('\\', "\\\\")
    );
    let resp_bad = handle_jsonrpc_line_with_jail(&req_bad, &ro_jail).unwrap_or_default();
    assert!(resp_bad.contains(r#""isError":true"#));
    assert!(resp_bad.contains("escapes allowed MCP read root"));

    // Read-only jail blocks write (`dry_run: false`)
    let req_write = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{}","query":"hello","replacement":"hi","dry_run":false}}}}}}"#,
        ok_file.to_string_lossy().replace('\\', "\\\\")
    );
    let resp_ro_write = handle_jsonrpc_line_with_jail(&req_write, &ro_jail).unwrap_or_default();
    assert!(resp_ro_write.contains(r#""isError":true"#));
    assert!(resp_ro_write.contains("read-only"));

    // Write jail allows atomic replacement inside write root
    let rw_jail = McpPathJail::from_roots(&[], &[allowed.to_string_lossy().into_owned()])
        .expect("valid write root");
    let resp_rw_write = handle_jsonrpc_line_with_jail(&req_write, &rw_jail).unwrap_or_default();
    assert!(resp_rw_write.contains(r#""isError":false"#));
    assert_eq!(
        fs::read_to_string(&ok_file).unwrap_or_default(),
        "hi world\n"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn workspace_tree_honors_order_txt_and_notebook_toml() {
    let root = mk_temp_dir("order");
    let sub = root.join("section");
    let _ = fs::create_dir_all(&sub);
    let _ = fs::write(root.join("alpha.md"), "# A\n");
    let _ = fs::write(root.join("zeta.md"), "# Z\n");
    let _ = fs::write(root.join("mid.md"), "# M\n");
    let _ = fs::write(
        root.join("_order.txt"),
        "# notebook order\nzeta.md\nmid.md\n",
    );

    let _ = fs::write(sub.join("b.md"), "# B\n");
    let _ = fs::write(sub.join("a.md"), "# A\n");
    let _ = fs::write(
        sub.join("notebook.toml"),
        "title = \"Section\"\norder = [\n  \"b.md\",\n  \"a.md\",\n]\n",
    );

    let tree = WorkspaceTree::scan(&root);
    let top_files: Vec<&str> = tree
        .entries()
        .iter()
        .filter(|e| !e.is_dir && e.depth == 0)
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(top_files[0], "zeta.md");
    assert_eq!(top_files[1], "mid.md");

    let sub_files: Vec<&str> = tree
        .entries()
        .iter()
        .filter(|e| !e.is_dir && e.depth == 1)
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(sub_files[0], "b.md");
    assert_eq!(sub_files[1], "a.md");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn wikilinks_backlinks_frontmatter_pills_and_pkm_index() {
    assert_eq!(
        parse_wikilink_at("See [[Roadmap|Q4 Plan]] now", 4),
        Some(("Q4 Plan".to_string(), "Roadmap".to_string(), 23))
    );

    let md = "---\ntags: [rust, win32]\nstatus: active\ndate: 2026-12-17\ncustom_long: value\n---\n\nSee [[TargetNote|target]] and #shipping\n- [ ] Ship v0.8.4\n- [x] Done item\nColor #1a2b3c is not a tag.\n";
    let doc = parse_document(md, Some("index.md"));
    let mut found_wl = false;
    for b in &doc.blocks {
        if let DocBlock::Frontmatter { entries } = b {
            let (pills, extra) = split_frontmatter_pills(entries);
            assert!(pills.iter().any(|(l, is_tag)| l == "#rust" && *is_tag));
            assert!(pills.iter().any(|(l, is_tag)| l == "#win32" && *is_tag));
            assert!(pills
                .iter()
                .any(|(l, is_tag)| l == "status: active" && !*is_tag));
            assert_eq!(extra.len(), 1);
            assert_eq!(extra[0].0, "custom_long");
        }
        if let DocBlock::Paragraph { spans, .. } = b {
            for s in spans {
                if s.style.link.as_deref() == Some(&format!("{WIKILINK_SCHEME}TargetNote")) {
                    assert_eq!(s.text, "target");
                    found_wl = true;
                }
            }
        }
    }
    assert!(found_wl, "expected parsed wikilink span");

    // Disk resolution, backlinks, and #tag / todo: rollup
    let root = mk_temp_dir("pkm");
    let idx = root.join("index.md");
    let target = root.join("TargetNote.md");
    let _ = fs::write(&idx, md);
    let _ = fs::write(&target, "# Target\n");

    let resolved = resolve_wikilink("TargetNote", Some(&idx), Some(&root));
    assert_eq!(resolved.as_deref(), Some(target.as_path()));

    let backlinks = find_backlinks(&target, &root, 20);
    assert_eq!(backlinks.len(), 1);
    assert_eq!(backlinks[0].rel_path, "index.md");

    let pkm = scan_workspace_pkm_index(&root, 100);
    assert!(pkm.iter().any(|i| i.label.starts_with("#rust — index.md")));
    assert!(pkm
        .iter()
        .any(|i| i.label.starts_with("#shipping — index.md")));
    assert!(pkm
        .iter()
        .any(|i| i.label.starts_with("todo: Ship v0.8.4 — index.md")));
    assert!(!pkm.iter().any(|i| i.label.contains("#1a2b3c")));
    assert!(!pkm.iter().any(|i| i.label.contains("Done item")));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn heading_anchor_slug_matching_covers_wikilinks_and_markdown_anchors() {
    use notezero::core::wikilinks::{heading_matches_anchor, slugify_heading};

    assert_eq!(slugify_heading("Deep Section"), "deep-section");
    assert_eq!(slugify_heading("Bottom Anchor! (v2)"), "bottom-anchor-v2");
    assert!(heading_matches_anchor("Deep Section", "deep-section"));
    assert!(heading_matches_anchor("Deep Section", "#deep-section"));
    assert!(heading_matches_anchor("Deep Section", "Deep Section"));
    assert!(heading_matches_anchor("Bottom Anchor", "bottom-anchor"));
    assert!(!heading_matches_anchor("Deep Section", ""));
    assert!(!heading_matches_anchor("Deep Section", "nonexistent"));
}
