//! Zero-dependency, UTF-8 char-boundary-safe line syntax tokenizer for fenced code blocks.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxTokenKind {
    Plain,
    Keyword,
    StringLit,
    Comment,
    Number,
    TypeName,
    MacroOrAttr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxSpan {
    pub start: usize,
    pub end: usize,
    pub kind: SyntaxTokenKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LangFamily {
    Rust,
    Python,
    JsTs,
    Json,
    Sql,
    Shell,
    Go,
    CFamily,
    YamlToml,
    PowerShell,
    Markup,
    Generic,
}

fn classify_lang(lang: &str) -> LangFamily {
    match lang.trim().to_ascii_lowercase().as_str() {
        "rust" | "rs" => LangFamily::Rust,
        "python" | "py" => LangFamily::Python,
        "javascript" | "js" | "typescript" | "ts" | "tsx" | "jsx" => LangFamily::JsTs,
        "json" | "jsonl" | "ndjson" => LangFamily::Json,
        "sql" | "postgres" | "postgresql" | "sqlite" => LangFamily::Sql,
        "bash" | "sh" | "shell" | "zsh" => LangFamily::Shell,
        "go" | "golang" => LangFamily::Go,
        "c" | "cpp" | "c++" | "cc" | "h" | "hpp" => LangFamily::CFamily,
        "yaml" | "yml" | "toml" | "ini" | "env" => LangFamily::YamlToml,
        "powershell" | "ps1" | "pwsh" => LangFamily::PowerShell,
        "html" | "htm" | "xml" | "svg" | "css" => LangFamily::Markup,
        _ => LangFamily::Generic,
    }
}

fn is_keyword(family: LangFamily, word: &str) -> bool {
    match family {
        LangFamily::Rust => matches!(
            word,
            "fn" | "let"
                | "mut"
                | "pub"
                | "struct"
                | "enum"
                | "impl"
                | "trait"
                | "for"
                | "in"
                | "while"
                | "loop"
                | "if"
                | "else"
                | "match"
                | "return"
                | "use"
                | "mod"
                | "const"
                | "static"
                | "type"
                | "where"
                | "async"
                | "await"
                | "true"
                | "false"
                | "self"
                | "Self"
                | "crate"
                | "super"
                | "ref"
                | "move"
                | "unsafe"
                | "extern"
                | "as"
                | "break"
                | "continue"
        ),
        LangFamily::Python => matches!(
            word,
            "def"
                | "class"
                | "return"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "in"
                | "while"
                | "import"
                | "from"
                | "as"
                | "with"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "pass"
                | "break"
                | "continue"
                | "lambda"
                | "yield"
                | "async"
                | "await"
                | "and"
                | "or"
                | "not"
                | "is"
                | "None"
                | "True"
                | "False"
        ),
        LangFamily::JsTs => matches!(
            word,
            "function"
                | "const"
                | "let"
                | "var"
                | "return"
                | "if"
                | "else"
                | "for"
                | "while"
                | "switch"
                | "case"
                | "default"
                | "break"
                | "continue"
                | "import"
                | "export"
                | "from"
                | "class"
                | "extends"
                | "new"
                | "async"
                | "await"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "typeof"
                | "interface"
                | "type"
                | "enum"
                | "true"
                | "false"
                | "null"
                | "undefined"
                | "this"
        ),
        LangFamily::Json => matches!(word, "true" | "false" | "null"),
        LangFamily::Sql => matches!(
            word.to_ascii_uppercase().as_str(),
            "SELECT"
                | "FROM"
                | "WHERE"
                | "INSERT"
                | "INTO"
                | "VALUES"
                | "UPDATE"
                | "SET"
                | "DELETE"
                | "CREATE"
                | "TABLE"
                | "ALTER"
                | "DROP"
                | "JOIN"
                | "LEFT"
                | "RIGHT"
                | "INNER"
                | "ON"
                | "GROUP"
                | "ORDER"
                | "BY"
                | "LIMIT"
                | "AS"
                | "AND"
                | "OR"
                | "NOT"
                | "NULL"
                | "TRUE"
                | "FALSE"
                | "DISTINCT"
                | "HAVING"
        ),
        LangFamily::Shell => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "in"
                | "do"
                | "done"
                | "while"
                | "case"
                | "esac"
                | "function"
                | "return"
                | "export"
                | "local"
                | "set"
                | "echo"
                | "true"
                | "false"
        ),
        LangFamily::Go => matches!(
            word,
            "func"
                | "package"
                | "import"
                | "var"
                | "const"
                | "type"
                | "struct"
                | "interface"
                | "return"
                | "if"
                | "else"
                | "for"
                | "range"
                | "switch"
                | "case"
                | "default"
                | "go"
                | "defer"
                | "chan"
                | "select"
                | "map"
                | "true"
                | "false"
                | "nil"
        ),
        LangFamily::CFamily => matches!(
            word,
            "int"
                | "void"
                | "char"
                | "bool"
                | "float"
                | "double"
                | "long"
                | "short"
                | "unsigned"
                | "signed"
                | "const"
                | "static"
                | "struct"
                | "enum"
                | "typedef"
                | "return"
                | "if"
                | "else"
                | "for"
                | "while"
                | "switch"
                | "case"
                | "break"
                | "continue"
                | "sizeof"
                | "class"
                | "public"
                | "private"
                | "namespace"
                | "auto"
                | "true"
                | "false"
                | "nullptr"
                | "NULL"
        ),
        LangFamily::YamlToml => matches!(word, "true" | "false" | "null" | "yes" | "no"),
        LangFamily::PowerShell => matches!(
            word.to_ascii_lowercase().as_str(),
            "function"
                | "param"
                | "if"
                | "elseif"
                | "else"
                | "foreach"
                | "for"
                | "while"
                | "return"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "switch"
                | "filter"
                | "begin"
                | "process"
                | "end"
        ),
        LangFamily::Markup | LangFamily::Generic => false,
    }
}

fn is_type_name(family: LangFamily, word: &str) -> bool {
    if matches!(family, LangFamily::Rust)
        && matches!(
            word,
            "u8" | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "bool"
                | "str"
                | "char"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
        )
    {
        return true;
    }
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.any(|c| c.is_ascii_lowercase())
}

fn push_span(out: &mut Vec<SyntaxSpan>, start: usize, end: usize, kind: SyntaxTokenKind) {
    if start >= end {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.kind == kind && last.end == start {
            last.end = end;
            return;
        }
    }
    out.push(SyntaxSpan { start, end, kind });
}

fn is_ident_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn is_ident_cont(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_line_comment(family: LangFamily, rest: &str) -> bool {
    match family {
        LangFamily::Rust | LangFamily::JsTs | LangFamily::Go | LangFamily::CFamily => {
            rest.starts_with("//")
        }
        LangFamily::Python | LangFamily::Shell | LangFamily::YamlToml | LangFamily::PowerShell => {
            rest.starts_with('#')
        }
        LangFamily::Sql => rest.starts_with("--"),
        LangFamily::Json | LangFamily::Markup | LangFamily::Generic => {
            rest.starts_with("//") || rest.starts_with("<!--")
        }
    }
}

/// Tokenizes a single line of code into contiguous, non-overlapping UTF-8 byte spans.
pub fn tokenize_code_line(lang: &str, line: &str) -> Vec<SyntaxSpan> {
    if line.is_empty() {
        return Vec::new();
    }
    let family = classify_lang(lang);
    let mut out = Vec::new();
    let mut idx = 0usize;
    let len = line.len();

    while idx < len {
        let rest = &line[idx..];
        let Some(ch) = rest.chars().next() else {
            break;
        };

        // Line comments
        if is_line_comment(family, rest) {
            push_span(&mut out, idx, len, SyntaxTokenKind::Comment);
            break;
        }

        // Rust attributes (#[...]) / C preprocessor (#include) / Python decorators (@...)
        if (matches!(family, LangFamily::Rust) && rest.starts_with("#["))
            || (matches!(family, LangFamily::CFamily) && ch == '#' && idx == 0)
            || (matches!(family, LangFamily::Python) && ch == '@')
        {
            let mut end = idx + ch.len_utf8();
            if matches!(family, LangFamily::Rust) {
                if let Some(close) = rest.find(']') {
                    end = idx + close + 1;
                } else {
                    end = len;
                }
            } else {
                while end < len {
                    let Some(c) = line[end..].chars().next() else {
                        break;
                    };
                    if c.is_whitespace() || c == '(' {
                        break;
                    }
                    end += c.len_utf8();
                }
            }
            push_span(&mut out, idx, end, SyntaxTokenKind::MacroOrAttr);
            idx = end;
            continue;
        }

        // String literals (", ', `)
        if matches!(ch, '"' | '\'' | '`')
            && !(ch == '\''
                && matches!(family, LangFamily::Rust)
                && rest[1..].starts_with(|c: char| is_ident_start(c)))
        {
            let quote = ch;
            let mut end = idx + quote.len_utf8();
            let mut escaped = false;
            while end < len {
                let Some(c) = line[end..].chars().next() else {
                    break;
                };
                end += c.len_utf8();
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == quote {
                    break;
                }
            }
            push_span(&mut out, idx, end, SyntaxTokenKind::StringLit);
            idx = end;
            continue;
        }

        // Numbers
        if ch.is_ascii_digit() {
            let mut end = idx + 1;
            while end < len {
                let Some(c) = line[end..].chars().next() else {
                    break;
                };
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            push_span(&mut out, idx, end, SyntaxTokenKind::Number);
            idx = end;
            continue;
        }

        // PowerShell / Shell $variables
        if ch == '$' && matches!(family, LangFamily::PowerShell | LangFamily::Shell) {
            let mut end = idx + 1;
            while end < len {
                let Some(c) = line[end..].chars().next() else {
                    break;
                };
                if is_ident_cont(c) {
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            let kind = if end > idx + 1 {
                SyntaxTokenKind::TypeName
            } else {
                SyntaxTokenKind::Plain
            };
            push_span(&mut out, idx, end, kind);
            idx = end;
            continue;
        }

        // Identifiers, keywords, macros, types
        if is_ident_start(ch) {
            let mut end = idx + ch.len_utf8();
            while end < len {
                let Some(c) = line[end..].chars().next() else {
                    break;
                };
                if is_ident_cont(c) {
                    end += c.len_utf8();
                } else {
                    break;
                }
            }
            let word = &line[idx..end];
            if matches!(family, LangFamily::Rust) && line[end..].starts_with('!') {
                end += 1;
                push_span(&mut out, idx, end, SyntaxTokenKind::MacroOrAttr);
            } else if is_keyword(family, word) {
                push_span(&mut out, idx, end, SyntaxTokenKind::Keyword);
            } else if is_type_name(family, word) {
                push_span(&mut out, idx, end, SyntaxTokenKind::TypeName);
            } else {
                push_span(&mut out, idx, end, SyntaxTokenKind::Plain);
            }
            idx = end;
            continue;
        }

        let step = ch.len_utf8();
        push_span(&mut out, idx, idx + step, SyntaxTokenKind::Plain);
        idx += step;
    }

    out
}

/// Detects a canonical tokenizer language name from a file path extension.
/// Returns `None` for plain text, Markdown, dotfiles (except `.env`), or unknown
/// extensions so plain-text editing incurs zero syntax-highlighting overhead.
pub fn detect_lang_from_path(path: Option<&str>) -> Option<&'static str> {
    let base = path?.rsplit(['/', '\\']).next()?.trim();
    if base.is_empty() {
        return None;
    }
    if base.eq_ignore_ascii_case(".env") {
        return Some("toml");
    }
    let (stem, ext) = base.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    match ext.to_ascii_lowercase().as_str() {
        "rs" => Some("rust"),
        "py" | "pyw" => Some("python"),
        "js" | "mjs" | "cjs" | "jsx" => Some("js"),
        "ts" | "mts" | "cts" | "tsx" => Some("ts"),
        "json" | "jsonl" | "ndjson" => Some("json"),
        "sql" => Some("sql"),
        "sh" | "bash" | "zsh" => Some("sh"),
        "go" => Some("go"),
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" => Some("cpp"),
        "yaml" | "yml" | "toml" | "ini" | "env" => Some("toml"),
        "ps1" | "psm1" | "psd1" => Some("powershell"),
        "html" | "htm" | "xml" | "svg" | "css" => Some("html"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_detect_lang_from_path_covers_code_and_skips_plain() {
        assert_eq!(detect_lang_from_path(Some("src/main.rs")), Some("rust"));
        assert_eq!(detect_lang_from_path(Some("app.TSX")), Some("ts"));
        assert_eq!(detect_lang_from_path(Some("Cargo.toml")), Some("toml"));
        assert_eq!(
            detect_lang_from_path(Some("script.ps1")),
            Some("powershell")
        );
        assert_eq!(detect_lang_from_path(Some(".env")), Some("toml"));
        assert_eq!(detect_lang_from_path(Some("dir/.env")), Some("toml"));
        assert_eq!(detect_lang_from_path(Some(".rs")), None);
        assert_eq!(detect_lang_from_path(Some("dir/.py")), None);
        assert_eq!(detect_lang_from_path(Some("foo.rs/README")), None);
        assert_eq!(detect_lang_from_path(Some("foo.rs\\Makefile")), None);
        assert_eq!(detect_lang_from_path(Some(".gitignore")), None);
        assert_eq!(detect_lang_from_path(Some("notes.txt")), None);
        assert_eq!(detect_lang_from_path(Some("README.md")), None);
        assert_eq!(detect_lang_from_path(None), None);
    }
}
