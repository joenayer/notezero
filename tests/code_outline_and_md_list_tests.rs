use notezero::core::md_list_edit::markdown_list_tab_indent;
use notezero::core::md_table_edit::{TableEdit, MAX_TABLE_EDIT_BYTES};
use notezero::core::reader::{extract_outline, parse_document};

fn apply_edit(src: &str, edit: &TableEdit) -> String {
    let mut out = String::with_capacity(src.len() + edit.replacement.len());
    out.push_str(&src[..edit.replace_start]);
    out.push_str(&edit.replacement);
    out.push_str(&src[edit.replace_end..]);
    out
}

#[test]
fn code_outline_extracts_rust_python_js_go_and_c_symbols() {
    let src = "\
// top-level comment: fn fake_comment() {}
# def fake_py():
-- fn fake_sql()
/* single-line comment */ fn after_single_blk() {}
/* block comment
   struct FakeInBlock {}
*/ fn after_multi_blk() {}
/* a */ /* unclosed
   fn fake_reopened() {}
*/
pub struct EditorConfig {
    pub tab_size: usize,
}

impl EditorConfig {
    pub async fn load_defaults(&self) -> bool {
        true
    }
}

def compute_score(items):
    return len(items)

export const handleClick = (e) => {
    return e;
};

func (s *Server) HandleRequest(w Response) {
}

int parse_header(const char* buf) {
    return 0;
}

Plain prose line that mentions struct and fn in passing.
";
    let doc = parse_document(src, Some("sample.rs"));
    let outline = extract_outline(&doc);
    let titles: Vec<&str> = outline.iter().map(|e| e.title.as_str()).collect();

    assert!(titles.contains(&"struct EditorConfig"), "got {titles:?}");
    assert!(titles.contains(&"impl EditorConfig"), "got {titles:?}");
    assert!(titles.contains(&"load_defaults()"), "got {titles:?}");
    assert!(titles.contains(&"compute_score()"), "got {titles:?}");
    assert!(titles.contains(&"handleClick()"), "got {titles:?}");
    assert!(titles.contains(&"HandleRequest()"), "got {titles:?}");
    assert!(titles.contains(&"parse_header()"), "got {titles:?}");
    assert!(titles.contains(&"after_single_blk()"), "got {titles:?}");
    assert!(titles.contains(&"after_multi_blk()"), "got {titles:?}");
    assert!(!titles.iter().any(|t| t.contains("fake_comment")));
    assert!(!titles.iter().any(|t| t.contains("fake_py")));
    assert!(!titles.iter().any(|t| t.contains("fake_sql")));
    assert!(!titles.iter().any(|t| t.contains("FakeInBlock")));
    assert!(!titles.iter().any(|t| t.contains("fake_reopened")));

    let method = outline
        .iter()
        .find(|e| e.title == "load_defaults()")
        .unwrap();
    assert_eq!(method.level, 2);
    let go_method = outline
        .iter()
        .find(|e| e.title == "HandleRequest()")
        .unwrap();
    assert_eq!(go_method.level, 2);
}

#[test]
fn code_outline_caps_entries_at_120_and_ignores_plain_prose() {
    let mut src = String::new();
    for i in 0..150 {
        src.push_str(&format!("fn symbol_{i}() {{}}\n"));
    }
    let doc = parse_document(&src, Some("many.rs"));
    let outline = extract_outline(&doc);
    assert_eq!(outline.len(), 120);

    let prose = parse_document(
        "Hello world.\nJust a regular note without code definitions.\n",
        Some("notes.txt"),
    );
    assert!(extract_outline(&prose).is_empty());

    let empty_doc = parse_document("", Some("empty.rs"));
    assert!(extract_outline(&empty_doc).is_empty());
    let unicode_src = "// 日本語コメント 🚀\n/* café */ fn greet_ok() {}\n";
    let unicode_doc = parse_document(unicode_src, Some("unicode.rs"));
    assert_eq!(extract_outline(&unicode_doc).len(), 1);
}

#[test]
fn md_list_tab_indent_and_outdent_bullets_checkboxes_and_ordered_lists() {
    let doc = "- [ ] First task\n1. Second item\nPlain line\n";
    // Indent checkbox line
    let e1 = markdown_list_tab_indent(doc, 6, false).expect("checkbox indent");
    let after1 = apply_edit(doc, &e1);
    assert!(after1.starts_with("  - [ ] First task\n"));
    assert_eq!(e1.select_start, 8);

    // Outdent checkbox line back to column 0
    let e2 = markdown_list_tab_indent(&after1, 8, true).expect("checkbox outdent");
    let after2 = apply_edit(&after1, &e2);
    assert_eq!(after2, doc);
    assert_eq!(e2.select_start, 6);

    // Indent ordered list item on line 2
    let line2_pos = doc.find("1. ").unwrap() + 3;
    let e3 = markdown_list_tab_indent(doc, line2_pos, false).expect("ordered indent");
    let after3 = apply_edit(doc, &e3);
    assert!(after3.contains("\n  1. Second item\n"));

    // Plain prose line returns None
    let plain_pos = doc.find("Plain").unwrap() + 2;
    assert!(markdown_list_tab_indent(doc, plain_pos, false).is_none());
}

#[test]
fn md_list_tab_handles_blockquotes_max_indent_and_large_file_guard() {
    let quoted = "> - Nested bullet\n";
    let e = markdown_list_tab_indent(quoted, 6, false).expect("quoted indent");
    assert_eq!(apply_edit(quoted, &e), ">   - Nested bullet\n");

    let deep = format!("{}- Deep item", " ".repeat(32));
    let noop = markdown_list_tab_indent(&deep, deep.len(), false).expect("max indent noop");
    assert!(noop.replacement.is_empty());
    assert_eq!(noop.replace_start, noop.replace_end);

    let huge = format!("- {}", "a".repeat(MAX_TABLE_EDIT_BYTES + 16));
    assert!(markdown_list_tab_indent(&huge, 2, false).is_none());

    // Empty input, column-0 outdent no-op, tab-indented outdent, alt markers, and mid-UTF-8 caret
    assert!(markdown_list_tab_indent("", 0, false).is_none());
    let col0_noop = markdown_list_tab_indent("- Item\n", 2, true).expect("col0 noop");
    assert!(col0_noop.replacement.is_empty());
    let tab_item = "\t* Bullet\n";
    let tab_out = markdown_list_tab_indent(tab_item, 4, true).expect("tab outdent");
    assert_eq!(apply_edit(tab_item, &tab_out), "* Bullet\n");
    let plus_item = "+ Plus\n";
    let plus_in = markdown_list_tab_indent(plus_item, 2, false).expect("plus indent");
    assert_eq!(apply_edit(plus_item, &plus_in), "  + Plus\n");
    let paren_item = "1) Ordered\n";
    let paren_in = markdown_list_tab_indent(paren_item, 3, false).expect("paren indent");
    assert_eq!(apply_edit(paren_item, &paren_in), "  1) Ordered\n");
    let uni = "- 日本語 🚀\n";
    let uni_in = markdown_list_tab_indent(uni, 3, false).expect("mid-utf8 indent");
    assert_eq!(apply_edit(uni, &uni_in), "  - 日本語 🚀\n");
}

#[test]
fn issue_134_hash_comment_code_files_detect_as_plaintext_and_extract_outline() {
    use notezero::core::reader::{detect_format, export_html, DocFormat};

    let py = "# Module header comment\nclass Service:\n    def __init__(self):\n        pass\n    def run(self):\n        return 42\n";
    assert_eq!(detect_format(Some("app.py"), py), DocFormat::PlainText);
    assert_eq!(
        detect_format(Some("scripts/deploy.sh"), "# Deploy script\necho hi\n"),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(Some("worker.rb"), "# Worker\nclass Job\nend\n"),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(Some("Makefile"), "# Build targets\nall:\n\techo ok\n"),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(
            Some("MAKEFILE"),
            "# Uppercase build targets\nall:\n\techo ok\n"
        ),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(Some("Dockerfile"), "# Base image\nFROM alpine:3.20\n"),
        DocFormat::PlainText
    );
    assert_eq!(
        detect_format(Some(r"scripts\deploy.sh"), "# Win path script\necho hi\n"),
        DocFormat::PlainText
    );
    // Markdown files and extensionless Markdown prose still detect as Markdown.
    assert_eq!(
        detect_format(Some("README.md"), "# Heading\nBody\n"),
        DocFormat::Markdown
    );
    assert_eq!(
        detect_format(Some("Makefile.md"), "# Heading\nBody\n"),
        DocFormat::Markdown
    );
    assert_eq!(
        detect_format(None, "# Heading\nBody\n"),
        DocFormat::Markdown
    );

    let doc = parse_document(py, Some("app.py"));
    assert_eq!(doc.format, DocFormat::PlainText);
    let titles: Vec<String> = extract_outline(&doc).into_iter().map(|e| e.title).collect();
    assert_eq!(titles, vec!["class Service", "__init__()", "run()"]);

    let html = export_html(&doc, "app.py", false);
    assert!(
        !html.contains("<h1"),
        "Python comment rendered as h1: {html}"
    );
}

#[test]
fn issue_134_code_outline_extracts_js_ts_generator_functions() {
    use notezero::core::reader::DocFormat;

    let js = "function* genItems() { yield 1; }\nexport async function* streamData(x) { yield x; }\nfunction *spacedGen() { yield 2; }\n";
    let doc = parse_document(js, Some("gen.ts"));
    assert_eq!(doc.format, DocFormat::PlainText);
    let titles: Vec<String> = extract_outline(&doc).into_iter().map(|e| e.title).collect();
    assert_eq!(titles, vec!["genItems()", "streamData()", "spacedGen()"]);
}
