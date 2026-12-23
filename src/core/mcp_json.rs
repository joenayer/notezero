//! Zero-dependency, 100% safe Rust JSON parser and serializer for NoteZero's MCP server.
//! Avoids float formatting (`core::fmt::float`) to keep the Win64 binary strictly under 1 MiB.

use std::fmt::Write as _;
use std::ops::Index;

const MAX_JSON_DEPTH: usize = 64;

/// Compact JSON value representation for JSON-RPC 2.0 / MCP messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

static NULL_SENTINEL: JsonValue = JsonValue::Null;

impl JsonValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut String) {
        match self {
            JsonValue::Null => out.push_str("null"),
            JsonValue::Bool(true) => out.push_str("true"),
            JsonValue::Bool(false) => out.push_str("false"),
            JsonValue::Int(n) => out.push_str(&n.to_string()),
            JsonValue::Str(s) => write_escaped_str(s, out),
            JsonValue::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_to(out);
                }
                out.push(']');
            }
            JsonValue::Object(entries) => {
                out.push('{');
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_escaped_str(k, out);
                    out.push(':');
                    v.write_to(out);
                }
                out.push('}');
            }
        }
    }
}

impl Index<&str> for JsonValue {
    type Output = JsonValue;
    fn index(&self, key: &str) -> &Self::Output {
        self.get(key).unwrap_or(&NULL_SENTINEL)
    }
}

impl Index<usize> for JsonValue {
    type Output = JsonValue;
    fn index(&self, idx: usize) -> &Self::Output {
        self.as_array()
            .and_then(|arr| arr.get(idx))
            .unwrap_or(&NULL_SENTINEL)
    }
}

pub fn write_escaped_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let code = c as u32;
                let _ = write!(out, "\\u{code:04x}");
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[inline(never)]
fn err_at(msg: &str, pos: usize) -> String {
    let mut s = String::with_capacity(msg.len() + 16);
    s.push_str(msg);
    s.push_str(" at byte ");
    let _ = write!(s, "{pos}");
    s
}

/// Parses a JSON value from `input`, rejecting trailing garbage or nesting deeper than `MAX_JSON_DEPTH`.
pub fn parse_json(input: &str) -> Result<JsonValue, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let val = parser
        .parse_value(0)
        .map_err(|(msg, pos)| err_at(msg, pos))?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(err_at("trailing characters", parser.pos));
    }
    Ok(val)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, (&'static str, usize)> {
        if depth > MAX_JSON_DEPTH {
            return Err(("JSON nesting depth limit exceeded", self.pos));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'n') => self.expect_literal(b"null", JsonValue::Null),
            Some(b't') => self.expect_literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.expect_literal(b"false", JsonValue::Bool(false)),
            Some(b'"') => self.parse_string().map(JsonValue::Str),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            _ => Err(("unexpected token", self.pos)),
        }
    }

    fn expect_literal(
        &mut self,
        lit: &[u8],
        val: JsonValue,
    ) -> Result<JsonValue, (&'static str, usize)> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(("invalid literal", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, (&'static str, usize)> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digit_start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        if self.pos == digit_start {
            return Err(("invalid number", start));
        }
        let int_end = self.pos;
        // Accept fractional/exponent parts syntactically without pulling dec2flt.
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while let Some(b'0'..=b'9') = self.peek() {
                self.pos += 1;
            }
        }
        let int_slice = std::str::from_utf8(self.bytes.get(start..int_end).unwrap_or(&[]))
            .map_err(|_| ("invalid utf-8 in number", start))?;
        let n = int_slice
            .parse::<i64>()
            .map_err(|_| ("integer out of range", start))?;
        Ok(JsonValue::Int(n))
    }

    fn parse_string(&mut self) -> Result<String, (&'static str, usize)> {
        if self.peek() != Some(b'"') {
            return Err(("expected '\"'", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(("unterminated escape sequence", self.pos));
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                        {
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let combined = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                            } else {
                                out.push('\u{FFFD}');
                            }
                        } else {
                            out.push(char::from_u32(u32::from(code)).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return Err(("invalid escape", self.pos)),
                }
            } else if b < 0x20 {
                return Err(("unescaped control char", self.pos));
            } else {
                let rest = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| ("invalid utf-8 in string", self.pos))?;
                let Some(ch) = rest.chars().next() else {
                    break;
                };
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err(("unterminated string", self.pos))
    }

    fn parse_hex4(&mut self) -> Result<u16, (&'static str, usize)> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(("short \\u escape", self.pos));
        };
        let s = std::str::from_utf8(slice).map_err(|_| ("invalid hex escape", self.pos))?;
        let v = u16::from_str_radix(s, 16).map_err(|_| ("invalid hex digits", self.pos))?;
        self.pos += 4;
        Ok(v)
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, (&'static str, usize)> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(("expected ',' or ']'", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, (&'static str, usize)> {
        self.pos += 1;
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(("expected ':'", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(("expected ',' or '}'", self.pos)),
            }
        }
    }
}
