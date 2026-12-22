//! Pure-Rust, zero-dependency, panic-free regex and extended-escape engine for NoteZero.
//!
//! Supports Notepad++-style Extended mode (`\n`, `\r`, `\t`, `\\`) and Regex mode:
//! literals, `.`, `^`, `$`, `\b`/`\B`, greedy and lazy quantifiers (`*`, `+`, `?`, `{m,n}`,
//! `*?`, `+?`, `??`, `{m,n}?`), `[abc]`/`[a-z]`/`[^a-z]`, `\d`/`\D`/`\w`/`\W`/`\s`/`\S`,
//! alternation `|`, capturing `(...)`, non-capturing `(?:...)`, inline flags `(?i)`/`(?s)`/`(?m)`,
//! and `$0`..`$9` / `\1`..`\9` backreferences in replacements.
//! Bounded step budget guarantees immunity against catastrophic backtracking (ReDoS).

use crate::core::regex_parse::{chars_eq, is_word_char, parse_pattern, Node, MAX_GROUPS};

const MAX_STEPS_PER_POS: usize = 50_000;
const MAX_BACKTRACK_ABORTS: usize = 4;
const MAX_RECURSION_DEPTH: usize = 256;

pub use crate::core::search::{expand_replacement, unescape_extended};

type Groups = [Option<(usize, usize)>; MAX_GROUPS];
type Cont<'c> = dyn FnMut(&mut MatchCtx<'_>, usize, &mut Groups) -> bool + 'c;

#[derive(Clone, Copy)]
struct RepeatSpec {
    min: usize,
    max: Option<usize>,
    lazy: bool,
}

/// Search matching mode mirroring Notepad++ Search Mode options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    #[default]
    Normal,
    Extended,
    Regex,
}

/// Result of a single regex match with UTF-8 byte spans for group 0..=9.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub groups: [Option<(usize, usize)>; MAX_GROUPS],
}

struct MatchCtx<'a> {
    haystack: &'a str,
    chars: &'a [(usize, char)],
    case_sensitive: bool,
    dot_matches_newline: bool,
    multiline: bool,
    steps: usize,
    depth: usize,
}

impl MatchCtx<'_> {
    fn byte_offset(&self, ci: usize) -> usize {
        self.chars.get(ci).map_or(self.haystack.len(), |&(b, _)| b)
    }

    fn match_atom(&self, node: &Node, pos: usize) -> bool {
        let Some(&(_, ch)) = self.chars.get(pos) else {
            return false;
        };
        match node {
            Node::Lit(target) => chars_eq(ch, *target, self.case_sensitive),
            Node::Any => self.dot_matches_newline || (ch != '\n' && ch != '\r'),
            Node::Class { negated, items } => {
                items.iter().any(|it| it.matches(ch, self.case_sensitive)) != *negated
            }
            _ => false,
        }
    }

    fn eval(&mut self, node: &Node, pos: usize, groups: &mut Groups, cont: &mut Cont<'_>) -> bool {
        self.steps = self.steps.saturating_add(1);
        if self.steps > MAX_STEPS_PER_POS || self.depth >= MAX_RECURSION_DEPTH {
            return false;
        }
        self.depth += 1;
        let res = self.eval_inner(node, pos, groups, cont);
        self.depth -= 1;
        res
    }

    fn eval_inner(
        &mut self,
        node: &Node,
        pos: usize,
        groups: &mut Groups,
        cont: &mut Cont<'_>,
    ) -> bool {
        match node {
            Node::Lit(_) | Node::Any | Node::Class { .. } => {
                self.match_atom(node, pos) && cont(self, pos + 1, groups)
            }
            Node::AnchorStart => {
                let at_start = if self.multiline {
                    pos == 0 || self.chars.get(pos - 1).is_some_and(|&(_, c)| c == '\n')
                } else {
                    pos == 0
                };
                at_start && cont(self, pos, groups)
            }
            Node::AnchorEnd => {
                let at_end = if self.multiline {
                    pos == self.chars.len()
                        || self
                            .chars
                            .get(pos)
                            .is_some_and(|&(_, c)| c == '\n' || c == '\r')
                } else {
                    pos == self.chars.len()
                };
                at_end && cont(self, pos, groups)
            }
            Node::WordBoundary { negated } => {
                let left = pos > 0
                    && self
                        .chars
                        .get(pos - 1)
                        .is_some_and(|&(_, c)| is_word_char(c));
                let right = self.chars.get(pos).is_some_and(|&(_, c)| is_word_char(c));
                ((left != right) != *negated) && cont(self, pos, groups)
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
            Node::ScopedFlags { flags, inner } => {
                let saved_cs = self.case_sensitive;
                let saved_dot = self.dot_matches_newline;
                let saved_ml = self.multiline;
                let new_cs = flags.case_sensitive.unwrap_or(saved_cs);
                let new_dot = flags.dot_matches_newline.unwrap_or(saved_dot);
                let new_ml = flags.multiline.unwrap_or(saved_ml);
                self.case_sensitive = new_cs;
                self.dot_matches_newline = new_dot;
                self.multiline = new_ml;
                let ok = self.eval(inner, pos, groups, &mut |ctx, p, g| {
                    ctx.case_sensitive = saved_cs;
                    ctx.dot_matches_newline = saved_dot;
                    ctx.multiline = saved_ml;
                    let r = cont(ctx, p, g);
                    ctx.case_sensitive = new_cs;
                    ctx.dot_matches_newline = new_dot;
                    ctx.multiline = new_ml;
                    r
                });
                self.case_sensitive = saved_cs;
                self.dot_matches_newline = saved_dot;
                self.multiline = saved_ml;
                ok
            }
            Node::Repeat {
                inner,
                min,
                max,
                lazy,
            } => self.eval_repeat(
                inner,
                RepeatSpec {
                    min: *min,
                    max: *max,
                    lazy: *lazy,
                },
                0,
                pos,
                groups,
                cont,
            ),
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

    fn eval_repeat_atomic(
        &mut self,
        inner: &Node,
        spec: RepeatSpec,
        pos: usize,
        groups: &mut Groups,
        cont: &mut Cont<'_>,
    ) -> bool {
        let limit = spec.max.unwrap_or(self.chars.len().saturating_sub(pos));
        if spec.lazy {
            let mut k = 0usize;
            while k < spec.min {
                if !self.match_atom(inner, pos + k) {
                    return false;
                }
                k += 1;
            }
            loop {
                self.steps = self.steps.saturating_add(1);
                if self.steps > MAX_STEPS_PER_POS {
                    return false;
                }
                let saved = *groups;
                if cont(self, pos + k, groups) {
                    return true;
                }
                *groups = saved;
                if k >= limit || !self.match_atom(inner, pos + k) {
                    return false;
                }
                k += 1;
            }
        }
        let mut matched = 0usize;
        while matched < limit && self.match_atom(inner, pos + matched) {
            matched += 1;
        }
        if matched < spec.min {
            return false;
        }
        for k in (spec.min..=matched).rev() {
            self.steps = self.steps.saturating_add(1);
            if self.steps > MAX_STEPS_PER_POS {
                return false;
            }
            let saved = *groups;
            if cont(self, pos + k, groups) {
                return true;
            }
            *groups = saved;
        }
        false
    }

    fn eval_repeat(
        &mut self,
        inner: &Node,
        spec: RepeatSpec,
        count: usize,
        pos: usize,
        groups: &mut Groups,
        cont: &mut Cont<'_>,
    ) -> bool {
        // Iterative fast path for atomic repeats (`a+`, `.*`, `.*?`, `\d+`, `[a-z]+`):
        // O(1) stack depth even on megabyte lines and ~10x faster than closure recursion.
        if count == 0 && matches!(inner, Node::Lit(_) | Node::Any | Node::Class { .. }) {
            return self.eval_repeat_atomic(inner, spec, pos, groups, cont);
        }
        if spec.lazy {
            if count >= spec.min {
                let saved = *groups;
                if cont(self, pos, groups) {
                    return true;
                }
                *groups = saved;
            }
            if spec.max.is_some_and(|m| count == m) {
                return false;
            }
            let saved = *groups;
            let ok = self.eval(inner, pos, groups, &mut |ctx, p, g| {
                if p == pos && count >= spec.min {
                    return false;
                }
                ctx.eval_repeat(inner, spec, count + 1, p, g, cont)
            });
            if !ok {
                *groups = saved;
            }
            return ok;
        }
        if let Some(m) = spec.max {
            if count == m {
                return cont(self, pos, groups);
            }
        }
        let saved = *groups;
        let greedy = self.eval(inner, pos, groups, &mut |ctx, p, g| {
            if p == pos && count >= spec.min {
                return false;
            }
            ctx.eval_repeat(inner, spec, count + 1, p, g, cont)
        });
        if greedy {
            return true;
        }
        *groups = saved;
        count >= spec.min && cont(self, pos, groups)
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
        let root = parse_pattern(pattern)?;
        Some(Self {
            root,
            case_sensitive,
        })
    }

    /// Finds all non-overlapping matches in `haystack`.
    /// Uses a per-position ReDoS backtracking budget so normal patterns scan arbitrarily
    /// large files without silently cutting off mid-file.
    pub fn find_all(&self, haystack: &str) -> Vec<RegexMatch> {
        let chars: Vec<(usize, char)> = haystack.char_indices().collect();
        let (line_only, first_lit) = leading_hint(&self.root);
        let mut ctx = MatchCtx {
            haystack,
            chars: &chars,
            case_sensitive: self.case_sensitive,
            dot_matches_newline: false,
            multiline: true,
            steps: 0,
            depth: 0,
        };
        let mut matches = Vec::new();
        let mut ci = 0usize;
        let mut aborts = 0usize;

        while ci <= chars.len() {
            if (line_only && ci > 0 && chars[ci - 1].1 != '\n')
                || first_lit.is_some_and(|lit| {
                    !chars
                        .get(ci)
                        .is_some_and(|&(_, ch)| chars_eq(ch, lit, self.case_sensitive))
                })
            {
                ci += 1;
                continue;
            }
            ctx.steps = 0;
            let mut groups = [None; MAX_GROUPS];
            let mut end_ci = None;
            let ok = ctx.eval(&self.root, ci, &mut groups, &mut |_, p, _| {
                end_ci = Some(p);
                true
            });
            if ctx.steps > MAX_STEPS_PER_POS {
                aborts += 1;
                if aborts >= MAX_BACKTRACK_ABORTS {
                    break;
                }
            }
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

fn leading_hint(node: &Node) -> (bool, Option<char>) {
    match node {
        Node::AnchorStart => (true, None),
        Node::Lit(c) => (false, Some(*c)),
        Node::Seq(ns) => ns.first().map_or((false, None), leading_hint),
        Node::Group { inner, .. } => leading_hint(inner),
        Node::ScopedFlags { .. } => (false, None),
        _ => (false, None),
    }
}
