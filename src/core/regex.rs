//! Pure-Rust, zero-dependency, panic-free regex and extended-escape engine for NoteZero.
//!
//! Supports Notepad++-style Extended mode (`\n`, `\r`, `\t`, `\\`) and Regex mode:
//! literals, `.`, `^`, `$`, `*`, `+`, `?`, `[abc]`/`[a-z]`/`[^a-z]`,
//! `\d`/`\D`/`\w`/`\W`/`\s`/`\S`, alternation `|`, capturing groups `(...)`,
//! and `$0`..`$9` / `\1`..`\9` backreferences in replacements.
//! Bounded step budget guarantees immunity against catastrophic backtracking (ReDoS).

const MAX_STEPS: usize = 50_000;
const MAX_GROUPS: usize = 10;

type Groups = [Option<(usize, usize)>; MAX_GROUPS];
type Cont<'c> = dyn FnMut(&mut MatchCtx<'_>, usize, &mut Groups) -> bool + 'c;

/// Search matching mode mirroring Notepad++ Search Mode options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    #[default]
    Normal,
    Extended,
    Regex,
}

/// Expands Notepad++ Extended escape sequences (`\n`, `\r`, `\t`, `\\`, `\0`).
pub fn unescape_extended(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('0') => out.push('\0'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Result of a single regex match with UTF-8 byte spans for group 0..=9.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub groups: [Option<(usize, usize)>; MAX_GROUPS],
}

#[derive(Debug, Clone)]
enum Node {
    Lit(char),
    Any,
    AnchorStart,
    AnchorEnd,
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
    },
    Group {
        index: usize,
        inner: Box<Node>,
    },
}

#[derive(Debug, Clone, Copy)]
enum ClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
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

    fn matches(self, ch: char, case_sensitive: bool) -> bool {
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
            Self::Word => ch.is_alphanumeric() || ch == '_',
            Self::NonWord => !(ch.is_alphanumeric() || ch == '_'),
            Self::Space => ch.is_whitespace(),
            Self::NonSpace => !ch.is_whitespace(),
        }
    }
}

fn chars_eq(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(&b)
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    next_group: usize,
}

impl Parser {
    fn new(pattern: &str) -> Self {
        Self {
            chars: pattern.chars().collect(),
            pos: 0,
            next_group: 1,
        }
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
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            branches.pop()
        } else {
            Some(Node::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Option<Node> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ')' || ch == '|' {
                break;
            }
            let atom = self.parse_atom()?;
            items.push(self.parse_quantifier(atom));
        }
        if items.len() == 1 {
            items.pop()
        } else {
            Some(Node::Seq(items))
        }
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
        if self.peek() == Some('?') {
            self.pos += 1;
        }
        Node::Repeat {
            inner: Box::new(atom),
            min,
            max,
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
            '(' => {
                let idx = if self.next_group < MAX_GROUPS {
                    let i = self.next_group;
                    self.next_group += 1;
                    i
                } else {
                    0
                };
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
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
            }
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            ')' | '|' | '*' | '+' | '?' => None,
            other => Some(Node::Lit(other)),
        }
    }

    fn parse_escape(&mut self) -> Option<Node> {
        let ch = self.next()?;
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

struct MatchCtx<'a> {
    haystack: &'a str,
    chars: &'a [(usize, char)],
    case_sensitive: bool,
    steps: usize,
}

impl MatchCtx<'_> {
    fn byte_offset(&self, ci: usize) -> usize {
        self.chars.get(ci).map_or(self.haystack.len(), |&(b, _)| b)
    }

    fn eval(&mut self, node: &Node, pos: usize, groups: &mut Groups, cont: &mut Cont<'_>) -> bool {
        self.steps = self.steps.saturating_add(1);
        if self.steps > MAX_STEPS {
            return false;
        }
        match node {
            Node::Lit(target) => {
                if let Some(&(_, ch)) = self.chars.get(pos) {
                    if chars_eq(ch, *target, self.case_sensitive) {
                        return cont(self, pos + 1, groups);
                    }
                }
                false
            }
            Node::Any => {
                if let Some(&(_, ch)) = self.chars.get(pos) {
                    if ch != '\n' && ch != '\r' {
                        return cont(self, pos + 1, groups);
                    }
                }
                false
            }
            Node::AnchorStart => {
                let at_start = pos == 0 || self.chars.get(pos - 1).is_some_and(|&(_, c)| c == '\n');
                at_start && cont(self, pos, groups)
            }
            Node::AnchorEnd => {
                let at_end = pos == self.chars.len()
                    || self
                        .chars
                        .get(pos)
                        .is_some_and(|&(_, c)| c == '\n' || c == '\r');
                at_end && cont(self, pos, groups)
            }
            Node::Class { negated, items } => {
                if let Some(&(_, ch)) = self.chars.get(pos) {
                    let hit = items.iter().any(|it| it.matches(ch, self.case_sensitive));
                    if hit != *negated {
                        return cont(self, pos + 1, groups);
                    }
                }
                false
            }
            Node::Seq(nodes) => self.eval_seq(nodes, pos, groups, cont),
            Node::Alt(branches) => {
                for br in branches {
                    let saved = *groups;
                    if self.eval(br, pos, groups, cont) {
                        return true;
                    }
                    *groups = saved;
                }
                false
            }
            Node::Group { index, inner } => {
                let start_byte = self.byte_offset(pos);
                let prev = groups[*index];
                let ok = self.eval(inner, pos, groups, &mut |ctx, p, g| {
                    let end_byte = ctx.byte_offset(p);
                    let saved_g = g[*index];
                    g[*index] = Some((start_byte, end_byte));
                    if cont(ctx, p, g) {
                        return true;
                    }
                    g[*index] = saved_g;
                    false
                });
                if !ok {
                    groups[*index] = prev;
                }
                ok
            }
            Node::Repeat { inner, min, max } => {
                self.eval_repeat(inner, (*min, *max), 0, pos, groups, cont)
            }
        }
    }

    fn eval_seq(
        &mut self,
        nodes: &[Node],
        pos: usize,
        groups: &mut Groups,
        cont: &mut Cont<'_>,
    ) -> bool {
        let Some((first, rest)) = nodes.split_first() else {
            return cont(self, pos, groups);
        };
        if rest.is_empty() {
            return self.eval(first, pos, groups, cont);
        }
        self.eval(first, pos, groups, &mut |ctx, p, g| {
            ctx.eval_seq(rest, p, g, cont)
        })
    }

    fn eval_repeat(
        &mut self,
        inner: &Node,
        bounds: (usize, Option<usize>),
        count: usize,
        pos: usize,
        groups: &mut Groups,
        cont: &mut Cont<'_>,
    ) -> bool {
        let (min, max) = bounds;
        if let Some(m) = max {
            if count == m {
                return cont(self, pos, groups);
            }
        }
        let saved = *groups;
        let greedy = self.eval(inner, pos, groups, &mut |ctx, p, g| {
            if p == pos && count >= min {
                return false;
            }
            ctx.eval_repeat(inner, bounds, count + 1, p, g, cont)
        });
        if greedy {
            return true;
        }
        *groups = saved;
        count >= min && cont(self, pos, groups)
    }
}

/// Compiled pure-Rust regular expression.
pub struct CompiledRegex {
    root: Node,
    case_sensitive: bool,
}

impl CompiledRegex {
    /// Compiles `pattern`. Returns `None` on empty or syntactically invalid patterns.
    pub fn compile(pattern: &str, case_sensitive: bool) -> Option<Self> {
        if pattern.is_empty() {
            return None;
        }
        let mut parser = Parser::new(pattern);
        let root = parser.parse_alt()?;
        (parser.pos == parser.chars.len()).then_some(Self {
            root,
            case_sensitive,
        })
    }

    /// Finds all non-overlapping matches in `haystack`.
    pub fn find_all(&self, haystack: &str) -> Vec<RegexMatch> {
        let chars: Vec<(usize, char)> = haystack.char_indices().collect();
        let mut ctx = MatchCtx {
            haystack,
            chars: &chars,
            case_sensitive: self.case_sensitive,
            steps: 0,
        };
        let mut matches = Vec::new();
        let mut ci = 0usize;

        while ci <= chars.len() && ctx.steps < MAX_STEPS {
            let mut groups = [None; MAX_GROUPS];
            let mut end_ci = None;
            let ok = ctx.eval(&self.root, ci, &mut groups, &mut |_, p, _| {
                end_ci = Some(p);
                true
            });
            if ok {
                if let Some(ec) = end_ci {
                    let start = ctx.byte_offset(ci);
                    let end = ctx.byte_offset(ec);
                    groups[0] = Some((start, end));
                    matches.push(RegexMatch { start, end, groups });
                    ci = if ec > ci { ec } else { ci + 1 };
                    continue;
                }
            }
            ci += 1;
        }
        matches
    }
}

/// Expands `$0`..`$9`, `\1`..`\9`, `\n`, `\r`, `\t`, and `\\` in a regex replacement template.
pub fn expand_replacement(template: &str, haystack: &str, m: &RegexMatch) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '$' {
            if let Some(idx) = chars.peek().and_then(|d| d.to_digit(10)) {
                chars.next();
                push_group(&mut out, haystack, m, idx as usize);
                continue;
            }
            out.push('$');
        } else if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(d) if d.is_ascii_digit() => {
                    if let Some(idx) = d.to_digit(10) {
                        push_group(&mut out, haystack, m, idx as usize);
                    }
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn push_group(out: &mut String, haystack: &str, m: &RegexMatch, idx: usize) {
    if let Some((s, e)) = m.groups.get(idx).copied().flatten() {
        if let Some(slice) = haystack.get(s..e) {
            out.push_str(slice);
        }
    }
}
