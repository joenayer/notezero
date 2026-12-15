# MicroPad Markdown Showcase #

Welcome to **MicroPad**, a fast, portable C11 Markdown viewer and editor.
This multi-line paragraph demonstrates automatic line merging,
*italic emphasis*, **bold text**, ***bold italic***, ~~strikethrough~~,
and `inline code` (including ``code with ` backtick inside``).

Setext Heading Level 1
======================

Setext Heading Level 2
----------------------

### Heading Level 3 ###
#### Heading Level 4
##### Heading Level 5
###### Heading Level 6

---

## Links, Images & Escapes

- Standard link: [CommonMark Spec](https://spec.commonmark.org/)
- Bare autolink: https://github.com/commonmark/cmark
- Angle autolink: <https://example.com/docs?v=1&mode=fast>
- Image: ![MicroPad Icon](https://example.com/assets/micropad.png)
- Escaped punctuation: \*not italic\*, \_not italic\_, \`not code\`, \[not a link\](url), and \\backslash.

## Blockquotes

> First-level quote with **bold** and `code`.
> Continues on the next line.
>> Second-level nested quote.
>>> Third-level deeply nested quote.

## Lists & GFM Task Lists

- Unordered item A
  - Nested item A.1
    - Deeply nested item A.1.a
* Unordered item B with *asterisk*
+ Unordered item C with + marker

1. First ordered step
2. Second ordered step
   1) Nested ordered sub-step
3. Third ordered step

### Release Checklist

- [x] Implement portable C11 CommonMark + GFM parser
- [ ] Add dark-theme HTML5 export preview
- [X] Escape raw HTML like <script>alert(1)</script>
- [ ] Run AddressSanitizer & UBSan stress suite

## Fenced Code Blocks

```c
#include "md_parser.h"

int main(void) {
    MdDocument doc;
    if (mp_md_parse("# Hello\n", 8, &doc)) {
        mp_md_free(&doc);
    }
    return 0;
}
```

~~~json
{
  "app": "MicroPad",
  "standard": "C11",
  "gfm": true,
  "raw_html_escaped": "<script>alert(1)</script>"
}
~~~

## GFM Table with Alignments

| Feature | Status | Coverage | Notes |
|:--------|:------:|---------:|-------|
| ATX & Setext Headings | **Done** | 100% | H1–H6 + trailing `#` |
| Fenced Code Blocks | **Done** | 100% | ```` ``` ```` and `~~~` |
| Task Lists | **Done** | 100% | Exact 1-based `source_line` |
| Inline `a|b` Escapes | **Done** | 100% | Respects code spans & `\|` |

***

*End of showcase document.*
