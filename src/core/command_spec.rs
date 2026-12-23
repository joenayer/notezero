//! Single zero-dependency `CommandSpec` registry driving CLI `--help`, shell completions
//! (`--completions powershell|bash|zsh`), and MCP tool metadata without drift.

use std::fmt::Write as _;

/// Supported shells for `--completions <shell>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionShell {
    PowerShell,
    Bash,
    Zsh,
}

impl CompletionShell {
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "powershell" | "pwsh" | "ps1" => Some(Self::PowerShell),
            "bash" => Some(Self::Bash),
            "zsh" => Some(Self::Zsh),
            _ => None,
        }
    }
}

/// Canonical specification for a NoteZero CLI flag.
#[derive(Debug, Clone, Copy)]
pub struct CliFlagSpec {
    pub long: &'static str,
    pub short: Option<&'static str>,
    pub value_hint: Option<&'static str>,
    pub summary: &'static str,
}

/// Canonical specification for a NoteZero MCP tool.
#[derive(Debug, Clone, Copy)]
pub struct McpToolSpec {
    pub name: &'static str,
    pub summary: &'static str,
    pub mutates: bool,
}

pub const CLI_FLAG_SPECS: &[CliFlagSpec] = &[
    CliFlagSpec {
        long: "--version",
        short: Some("-V"),
        value_hint: None,
        summary: "Print version and exit",
    },
    CliFlagSpec {
        long: "--help",
        short: Some("-h"),
        value_hint: None,
        summary: "Print this help message and exit (also /?)",
    },
    CliFlagSpec {
        long: "--new-window",
        short: Some("-n"),
        value_hint: None,
        summary: "Open a separate window instead of reusing the running instance",
    },
    CliFlagSpec {
        long: "--portable",
        short: None,
        value_hint: None,
        summary: "Store settings & session next to the executable (zero registry)",
    },
    CliFlagSpec {
        long: "--export-html",
        short: None,
        value_hint: Some("<IN> <OUT>"),
        summary: "Export any supported file to standalone offline HTML5",
    },
    CliFlagSpec {
        long: "--export-pdf",
        short: None,
        value_hint: Some("<IN> <OUT>"),
        summary: "Export any supported file to standalone native PDF 1.4",
    },
    CliFlagSpec {
        long: "--find-in-files",
        short: None,
        value_hint: Some("<DIR> <Q>"),
        summary:
            "Search folder recursively (--include --exclude --case --regex --extended --whole-word)",
    },
    CliFlagSpec {
        long: "--include",
        short: None,
        value_hint: Some("<GLOB>"),
        summary: "Include file glob for --find-in-files (e.g. *.rs;*.md)",
    },
    CliFlagSpec {
        long: "--exclude",
        short: None,
        value_hint: Some("<GLOB>"),
        summary: "Exclude file or directory glob for --find-in-files",
    },
    CliFlagSpec {
        long: "--case",
        short: None,
        value_hint: None,
        summary: "Case-sensitive matching for --find-in-files",
    },
    CliFlagSpec {
        long: "--whole-word",
        short: None,
        value_hint: None,
        summary: "Whole-word boundary matching for --find-in-files",
    },
    CliFlagSpec {
        long: "--regex",
        short: None,
        value_hint: None,
        summary: "Regular expression matching for --find-in-files",
    },
    CliFlagSpec {
        long: "--extended",
        short: None,
        value_hint: None,
        summary: "Extended escape sequences (\\n, \\t) for --find-in-files",
    },
    CliFlagSpec {
        long: "--mcp",
        short: None,
        value_hint: None,
        summary: "Run headless stdio JSON-RPC 2.0 MCP server for AI coding agents",
    },
    CliFlagSpec {
        long: "--read-root",
        short: None,
        value_hint: Some("<DIR>"),
        summary: "Confine MCP reads to <DIR> (repeatable; alias: --automation-read-root)",
    },
    CliFlagSpec {
        long: "--write-root",
        short: None,
        value_hint: Some("<DIR>"),
        summary: "Confine MCP writes to <DIR> (repeatable; alias: --automation-write-root)",
    },
    CliFlagSpec {
        long: "--automation-read-root",
        short: None,
        value_hint: Some("<DIR>"),
        summary: "Craft-compatible alias for --read-root",
    },
    CliFlagSpec {
        long: "--automation-write-root",
        short: None,
        value_hint: Some("<DIR>"),
        summary: "Craft-compatible alias for --write-root",
    },
    CliFlagSpec {
        long: "--completions",
        short: None,
        value_hint: Some("<powershell|bash|zsh>"),
        summary: "Print shell completion script to stdout and exit",
    },
    CliFlagSpec {
        long: "--dark",
        short: None,
        value_hint: None,
        summary: "Use Dark Mica palette with --export-html",
    },
    CliFlagSpec {
        long: "--theme",
        short: None,
        value_hint: Some("<system|light|dark|paper>"),
        summary: "Override theme palette for GUI launch or --export-html",
    },
    CliFlagSpec {
        long: "--benchmark-exit",
        short: None,
        value_hint: None,
        summary: "Exit immediately after first paint (startup benchmark)",
    },
];

pub const MCP_TOOL_SPECS: &[McpToolSpec] = &[
    McpToolSpec {
        name: "notezero_read_file",
        summary: "Read file slice with encoding/stats",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_search_files",
        summary: "Search folder recursively",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_replace_in_file",
        summary: "Atomic search/replace in file",
        mutates: true,
    },
    McpToolSpec {
        name: "notezero_diff_files",
        summary: "Compute unified diff of two files",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_export_html",
        summary: "Render file to offline HTML5",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_text_ops",
        summary: "Sort, dedupe, case, JSON format",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_document_outline",
        summary: "Extract structural outline",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_run_macro",
        summary: "Replay .nzmacro script on text",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_stats",
        summary: "Detect format & count lines/words/bytes",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_clean_ai",
        summary: "Strip AI artifacts & smart quotes",
        mutates: false,
    },
    McpToolSpec {
        name: "notezero_column_edit",
        summary: "Rectangular block column edit",
        mutates: false,
    },
];

/// Formats the `OPTIONS:` section of `--help` directly from `CLI_FLAG_SPECS`.
pub fn format_cli_options() -> String {
    let mut out = String::with_capacity(1024);
    for spec in CLI_FLAG_SPECS {
        let mut left = String::new();
        if let Some(s) = spec.short {
            left.push_str(s);
            left.push_str(", ");
        }
        left.push_str(spec.long);
        if let Some(v) = spec.value_hint {
            left.push(' ');
            left.push_str(v);
        }
        if left.len() < 28 {
            out.push_str("  ");
            out.push_str(&left);
            for _ in left.len()..30 {
                out.push(' ');
            }
            out.push_str(spec.summary);
            out.push('\n');
        } else {
            out.push_str("  ");
            out.push_str(&left);
            out.push_str("\n                                ");
            out.push_str(spec.summary);
            out.push('\n');
        }
    }
    out.push_str(
        "  /A                            Open files as Windows-1252 ANSI (Notepad parity)\n",
    );
    out.push_str("  /W                            Open files as UTF-16 LE (Notepad parity)\n");
    out.push_str("  --                            Treat all remaining arguments as file paths");
    out
}

/// Generates a zero-dependency shell completion script directly from `CLI_FLAG_SPECS`.
pub fn generate_completions(shell: CompletionShell) -> String {
    let mut out = String::with_capacity(1400);
    match shell {
        CompletionShell::PowerShell => {
            out.push_str("Register-ArgumentCompleter -Native -CommandName notezero,notezero.exe -ScriptBlock {\n");
            out.push_str("    param($wordToComplete, $commandAst, $cursorPosition)\n");
            out.push_str("    $flags = @(\n");
            for spec in CLI_FLAG_SPECS {
                let desc = spec.summary.replace('\'', "''");
                let _ = writeln!(out,
                    "        [System.Management.Automation.CompletionResult]::new('{}', '{}', 'ParameterValue', '{}')",
                    spec.long, spec.long, desc
                );
                if let Some(short) = spec.short {
                    let _ = writeln!(out,
                        "        [System.Management.Automation.CompletionResult]::new('{}', '{}', 'ParameterValue', '{}')",
                        short, short, desc
                    );
                }
            }
            out.push_str("    )\n");
            out.push_str(
                "    $flags | Where-Object { $_.CompletionText -like \"$wordToComplete*\" }\n",
            );
            out.push_str("}\n");
        }
        CompletionShell::Bash => {
            let mut words = Vec::with_capacity(CLI_FLAG_SPECS.len() + 6);
            for spec in CLI_FLAG_SPECS {
                words.push(spec.long);
                if let Some(short) = spec.short {
                    words.push(short);
                }
            }
            out.push_str("_notezero_completions() {\n");
            out.push_str("    local cur=\"${COMP_WORDS[COMP_CWORD]}\"\n");
            out.push_str("    local prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n");
            out.push_str("    if [[ \"$prev\" == \"--theme\" ]]; then\n");
            out.push_str(
                "        COMPREPLY=( $(compgen -W \"system light dark paper\" -- \"$cur\") )\n",
            );
            out.push_str("        return\n    fi\n");
            out.push_str("    if [[ \"$prev\" == \"--completions\" ]]; then\n");
            out.push_str(
                "        COMPREPLY=( $(compgen -W \"powershell bash zsh\" -- \"$cur\") )\n",
            );
            out.push_str("        return\n    fi\n");
            let _ = write!(out,
                "    if [[ \"$cur\" == -* ]]; then\n        COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") )\n    else\n        COMPREPLY=( $(compgen -f -- \"$cur\") )\n    fi\n",
                words.join(" ")
            );
            out.push_str("}\ncomplete -F _notezero_completions notezero\n");
        }
        CompletionShell::Zsh => {
            out.push_str("#compdef notezero\n_notezero() {\n    _arguments \\\n");
            for spec in CLI_FLAG_SPECS {
                let desc = spec
                    .summary
                    .replace('\'', "'\\''")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                let suffix = match spec.value_hint {
                    Some(v) => format!("[{desc}]:value:{v}"),
                    None => format!("[{desc}]"),
                };
                if let Some(short) = spec.short {
                    let _ = writeln!(
                        out,
                        "        '({short} {})'{{{short},{}}}'{suffix}' \\",
                        spec.long, spec.long
                    );
                } else {
                    let _ = writeln!(out, "        '{}{suffix}' \\", spec.long);
                }
            }
            out.push_str("        '*:file:_files'\n}\ncompdef _notezero notezero\n");
        }
    }
    out
}
