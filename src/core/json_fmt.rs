//! Zero-dependency recursive-descent RFC 8259 JSON validator & pretty-printer.

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, out: &mut String, indent: usize, depth: usize) -> Result<(), String> {
        if depth > 128 {
            return Err("JSON nesting depth exceeds 128".to_owned());
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(format!("Unexpected EOF at byte {}", self.pos));
        };
        match b {
            b'{' => self.parse_object(out, indent, depth + 1),
            b'[' => self.parse_array(out, indent, depth + 1),
            b'"' => self.parse_string(out),
            b't' => self.parse_literal(b"true", out),
            b'f' => self.parse_literal(b"false", out),
            b'n' => self.parse_literal(b"null", out),
            b'-' | b'0'..=b'9' => self.parse_number(out),
            _ => Err(format!(
                "Unexpected token '{}' at byte {}",
                b as char, self.pos
            )),
        }
    }

    fn parse_object(
        &mut self,
        out: &mut String,
        indent: usize,
        depth: usize,
    ) -> Result<(), String> {
        self.pos += 1; // '{'
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            out.push_str("{}");
            return Ok(());
        }
        out.push_str("{\n");
        let child_indent = indent + 2;
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("Expected object key string at byte {}", self.pos));
            }
            push_spaces(out, child_indent);
            self.parse_string(out)?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("Expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            out.push_str(": ");
            self.parse_value(out, child_indent, depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    out.push_str(",\n");
                }
                Some(b'}') => {
                    self.pos += 1;
                    out.push('\n');
                    push_spaces(out, indent);
                    out.push('}');
                    return Ok(());
                }
                _ => return Err(format!("Expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn parse_array(&mut self, out: &mut String, indent: usize, depth: usize) -> Result<(), String> {
        self.pos += 1; // '['
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            out.push_str("[]");
            return Ok(());
        }
        out.push_str("[\n");
        let child_indent = indent + 2;
        loop {
            self.skip_ws();
            push_spaces(out, child_indent);
            self.parse_value(out, child_indent, depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    out.push_str(",\n");
                }
                Some(b']') => {
                    self.pos += 1;
                    out.push('\n');
                    push_spaces(out, indent);
                    out.push(']');
                    return Ok(());
                }
                _ => return Err(format!("Expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_string(&mut self, out: &mut String) -> Result<(), String> {
        let start = self.pos;
        self.pos += 1; // opening '"'
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                let s = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "Invalid UTF-8 in string".to_owned())?;
                out.push_str(s);
                return Ok(());
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err("Unterminated escape in JSON string".to_owned());
                };
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.pos += 1,
                    b'u' => {
                        self.pos += 1;
                        if self.pos + 4 > self.bytes.len()
                            || !self.bytes[self.pos..self.pos + 4]
                                .iter()
                                .all(u8::is_ascii_hexdigit)
                        {
                            return Err(format!("Invalid \\u escape at byte {}", self.pos));
                        }
                        self.pos += 4;
                    }
                    _ => {
                        return Err(format!(
                            "Invalid escape '\\{}' at byte {}",
                            esc as char, self.pos
                        ))
                    }
                }
            } else if b < 0x20 {
                return Err(format!("Unescaped control character at byte {}", self.pos));
            } else {
                self.pos += 1;
            }
        }
        Err("Unterminated JSON string".to_owned())
    }

    fn parse_literal(&mut self, lit: &[u8], out: &mut String) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            if let Ok(s) = std::str::from_utf8(lit) {
                out.push_str(s);
            }
            Ok(())
        } else {
            Err(format!("Invalid literal at byte {}", self.pos))
        }
    }

    fn parse_number(&mut self, out: &mut String) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("Invalid number at byte {}", self.pos)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("Expected digit after decimal at byte {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("Expected exponent digit at byte {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if let Ok(s) = std::str::from_utf8(&self.bytes[start..self.pos]) {
            out.push_str(s);
        }
        Ok(())
    }
}

fn push_spaces(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

/// Validates RFC 8259 JSON and returns a 2-space-indented formatted string.
pub(crate) fn parse_and_format_json(input: &str) -> Result<String, String> {
    let mut parser = JsonParser::new(input);
    let mut out = String::with_capacity(input.len() + 64);
    parser.parse_value(&mut out, 0, 0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("Trailing characters at byte {}", parser.pos));
    }
    Ok(out)
}

/// Strips JSONC `//` line comments, `/* ... */` block comments, and trailing commas
/// before `]` / `}` outside string literals so `tsconfig.json` & `.vscode/*.json` format cleanly.
pub(crate) fn strip_jsonc(input: &str) -> String {
    let mut no_comments = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            let ch = input[i..].chars().next().unwrap_or(' ');
            no_comments.push(ch);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                let esc = input[i..].chars().next().unwrap_or(' ');
                no_comments.push(esc);
                i += esc.len_utf8();
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_str = true;
            no_comments.push('"');
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = input[i..].chars().next().unwrap_or(' ');
            no_comments.push(ch);
            i += ch.len_utf8();
        }
    }

    let mut out = String::with_capacity(no_comments.len());
    let nb = no_comments.as_bytes();
    let mut j = 0;
    in_str = false;
    while j < nb.len() {
        let b = nb[j];
        if in_str {
            let ch = no_comments[j..].chars().next().unwrap_or(' ');
            out.push(ch);
            if b == b'\\' && j + 1 < nb.len() {
                j += 1;
                let esc = no_comments[j..].chars().next().unwrap_or(' ');
                out.push(esc);
                j += esc.len_utf8();
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            j += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            j += 1;
        } else if b == b',' {
            let mut k = j + 1;
            while k < nb.len() && matches!(nb[k], b' ' | b'\t' | b'\r' | b'\n') {
                k += 1;
            }
            if k < nb.len() && matches!(nb[k], b']' | b'}') {
                j += 1;
                continue;
            }
            out.push(',');
            j += 1;
        } else {
            let ch = no_comments[j..].chars().next().unwrap_or(' ');
            out.push(ch);
            j += ch.len_utf8();
        }
    }
    out
}
