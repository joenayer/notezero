//! AST and recursive-descent parser for NoteZero's pure-Rust regex engine.
//!
//! Supports literals, `.`, `^`, `$`, `\b`/`\B`, `*`/`+`/`?`/`{m,n}` (both greedy
//! and lazy `*?`/`+?`/`??`/`{m,n}?`), character classes `[abc]`/`[a-z]`/`[^a-z]`,
//! `\d`/`\D`/`\w`/`\W`/`\s`/`\S`, alternation `|`, capturing `(...)`,
//! non-capturing `(?:...)`, and inline flags `(?i)`/`(?s)`/`(?m)` (standalone or scoped).

pub(crate) const MAX_GROUPS: usize = 10;
const MAX_PARSE_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FlagPatch {
    pub(crate) case_sensitive: Option<bool>,
    pub(crate) dot_matches_newline: Option<bool>,
    pub(crate) multiline: Option<bool>,
}

#[derive(Debug, Clone)]
pub(crate) enum Node {
    Lit(char),
    Any,
    AnchorStart,
    AnchorEnd,
    WordBoundary {
        negated: bool,
    },
    Class {
        negated: bool,
        items: Vec<ClassItem>,
    },
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        inner: Box<Node>,
        min: usize,
        max: Option<usize>,
        lazy: bool,
    },
    Group {
        index: usize,
        inner: Box<Node>,
    },
    ScopedFlags {
        flags: FlagPatch,
        inner: Box<Node>,
    },
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

pub(crate) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub(crate) fn chars_eq(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(&b)
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}

impl ClassItem {
    fn from_escape(ch: char) -> Option<Self> {
        match ch {
            'd' => Some(Self::Digit),
            'D' => Some(Self::NonDigit),
            'w' => Some(Self::Word),
            'W' => Some(Self::NonWord),
            's' => Some(Self::Space),
            'S' => Some(Self::NonSpace),
            _ => None,
        }
    }

    pub(crate) fn matches(self, ch: char, case_sensitive: bool) -> bool {
        match self {
            Self::Single(c) => chars_eq(ch, c, case_sensitive),
            Self::Range(lo, hi) => {
                if case_sensitive {
                    ch >= lo && ch <= hi
                } else {
                    let lc = ch.to_lowercase().next().unwrap_or(ch);
                    let llo = lo.to_lowercase().next().unwrap_or(lo);
                    let lhi = hi.to_lowercase().next().unwrap_or(hi);
                    lc >= llo && lc <= lhi
                }
            }
            Self::Digit => ch.is_ascii_digit(),
            Self::NonDigit => !ch.is_ascii_digit(),
            Self::Word => is_word_char(ch),
            Self::NonWord => !is_word_char(ch),
            Self::Space => ch.is_whitespace(),
            Self::NonSpace => !ch.is_whitespace(),
        }
    }
}

pub(crate) fn parse_pattern(pattern: &str) -> Option<Node> {
    if pattern.is_empty() {
        return None;
    }
    let mut parser = Parser::new(pattern);
    let root = parser.parse_alt()?;
    (parser.pos == parser.chars.len()).then_some(root)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    next_group: usize,
    depth: usize,
}

impl Parser {
    fn new(pattern: &str) -> Self {
        Self {
            chars: pattern.chars().collect(),
            pos: 0,
            next_group: 1,
            depth: 0,
        }
    }

    fn with_depth<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_PARSE_DEPTH {
            return None;
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Option<Node> {
        self.with_depth(|p| {
            if let Some(flags) = p.try_parse_standalone_flags() {
                let inner = p.parse_alt()?;
                return Some(Node::ScopedFlags {
                    flags,
                    inner: Box::new(inner),
                });
            }
            let mut branches = vec![p.parse_seq()?];
            while p.peek() == Some('|') {
                p.pos += 1;
                branches.push(p.parse_seq()?);
            }
            if branches.len() == 1 {
                branches.pop()
            } else {
                Some(Node::Alt(branches))
            }
        })
    }

    fn parse_seq(&mut self) -> Option<Node> {
        self.with_depth(|p| {
            let mut items = Vec::new();
            while let Some(ch) = p.peek() {
                if ch == ')' || ch == '|' {
                    break;
                }
                if let Some(flags) = p.try_parse_standalone_flags() {
                    let rest = p.parse_seq()?;
                    items.push(Node::ScopedFlags {
                        flags,
                        inner: Box::new(rest),
                    });
                    break;
                }
                let atom = p.parse_atom()?;
                items.push(p.parse_quantifier(atom));
            }
            if items.len() == 1 {
                items.pop()
            } else {
                Some(Node::Seq(items))
            }
        })
    }

    /// Parses a standalone inline-flag directive like `(?i)`, `(?-i)`, `(?is)` when followed by `)`.
    /// Rewinds `self.pos` and returns `None` for non-capturing `(?:...)` or scoped `(?i:...)`.
    fn try_parse_standalone_flags(&mut self) -> Option<FlagPatch> {
        let save = self.pos;
        if self.peek() != Some('(') || self.chars.get(self.pos + 1) != Some(&'?') {
            return None;
        }
        self.pos += 2;
        let (flags, saw_flag) = self.parse_flag_letters()?;
        if saw_flag && self.peek() == Some(')') {
            self.pos += 1;
            return Some(flags);
        }
        self.pos = save;
        None
    }

    /// Reads `[ims]*(-[ims]+)?` flag letters, stopping at `)` or `:`.
    fn parse_flag_letters(&mut self) -> Option<(FlagPatch, bool)> {
        let mut patch = FlagPatch::default();
        let mut negated = false;
        let mut saw_flag = false;
        let mut saw_after_dash = false;
        while let Some(ch) = self.peek() {
            match ch {
                ')' | ':' => break,
                '-' => {
                    if negated {
                        return None;
                    }
                    negated = true;
                    self.pos += 1;
                }
                'i' => {
                    patch.case_sensitive = Some(negated);
                    saw_flag = true;
                    if negated {
                        saw_after_dash = true;
                    }
                    self.pos += 1;
                }
                's' => {
                    patch.dot_matches_newline = Some(!negated);
                    saw_flag = true;
                    if negated {
                        saw_after_dash = true;
                    }
                    self.pos += 1;
                }
                'm' => {
                    patch.multiline = Some(!negated);
                    saw_flag = true;
                    if negated {
                        saw_after_dash = true;
                    }
                    self.pos += 1;
                }
                _ => return None,
            }
        }
        if negated && !saw_after_dash {
            return None;
        }
        Some((patch, saw_flag))
    }

    fn parse_quantifier(&mut self, atom: Node) -> Node {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.pos += 1;
                (0, None)
            }
            Some('+') => {
                self.pos += 1;
                (1, None)
            }
            Some('?') => {
                self.pos += 1;
                (0, Some(1))
            }
            Some('{') => {
                if let Some(bounds) = self.parse_brace_quantifier() {
                    bounds
                } else {
                    return atom;
                }
            }
            _ => return atom,
        };
        let lazy = if self.peek() == Some('?') {
            self.pos += 1;
            true
        } else {
            false
        };
        Node::Repeat {
            inner: Box::new(atom),
            min,
            max,
            lazy,
        }
    }

    fn parse_brace_quantifier(&mut self) -> Option<(usize, Option<usize>)> {
        let save = self.pos;
        self.pos += 1; // '{'
        let min = self.parse_digits()?;
        let max = match self.peek() {
            Some('}') => {
                self.pos += 1;
                Some(min)
            }
            Some(',') => {
                self.pos += 1;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    None
                } else {
                    let hi = self.parse_digits()?;
                    if self.next() != Some('}') || hi < min {
                        self.pos = save;
                        return None;
                    }
                    Some(hi)
                }
            }
            _ => {
                self.pos = save;
                return None;
            }
        };
        Some((min, max))
    }

    fn parse_digits(&mut self) -> Option<usize> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        s.parse::<usize>().ok()
    }

    fn parse_atom(&mut self) -> Option<Node> {
        match self.next()? {
            '.' => Some(Node::Any),
            '^' => Some(Node::AnchorStart),
            '$' => Some(Node::AnchorEnd),
            '(' => self.parse_group(),
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            ')' | '|' | '*' | '+' | '?' => None,
            other => Some(Node::Lit(other)),
        }
    }

    fn parse_group(&mut self) -> Option<Node> {
        self.with_depth(|p| {
            if p.peek() == Some('?') {
                p.pos += 1;
                if p.peek() == Some(':') {
                    p.pos += 1;
                    let inner = p.parse_alt()?;
                    return (p.next() == Some(')')).then_some(inner);
                }
                let (flags, saw_flag) = p.parse_flag_letters()?;
                if !saw_flag || p.next() != Some(':') {
                    return None;
                }
                let inner = p.parse_alt()?;
                if p.next() != Some(')') {
                    return None;
                }
                return Some(Node::ScopedFlags {
                    flags,
                    inner: Box::new(inner),
                });
            }
            let idx = if p.next_group < MAX_GROUPS {
                let i = p.next_group;
                p.next_group += 1;
                i
            } else {
                0
            };
            let inner = p.parse_alt()?;
            if p.next() != Some(')') {
                return None;
            }
            if idx == 0 {
                Some(inner)
            } else {
                Some(Node::Group {
                    index: idx,
                    inner: Box::new(inner),
                })
            }
        })
    }

    fn parse_escape(&mut self) -> Option<Node> {
        let ch = self.next()?;
        if ch == 'b' {
            return Some(Node::WordBoundary { negated: false });
        }
        if ch == 'B' {
            return Some(Node::WordBoundary { negated: true });
        }
        if let Some(item) = ClassItem::from_escape(ch) {
            return Some(Node::Class {
                negated: false,
                items: vec![item],
            });
        }
        let lit = match ch {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '0' => '\0',
            other => other,
        };
        Some(Node::Lit(lit))
    }

    fn parse_class(&mut self) -> Option<Node> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ']' && !items.is_empty() {
                self.pos += 1;
                return Some(Node::Class { negated, items });
            }
            let first = if ch == '\\' {
                self.pos += 1;
                let esc = self.next()?;
                if let Some(item) = ClassItem::from_escape(esc) {
                    items.push(item);
                    continue;
                }
                match esc {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\x08',
                    other => other,
                }
            } else {
                self.pos += 1;
                ch
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&c| c != ']') {
                self.pos += 1;
                items.push(ClassItem::Range(first, self.next()?));
            } else {
                items.push(ClassItem::Single(first));
            }
        }
        None
    }
}
