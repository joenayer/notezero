//! Incremental Markdown AST block parse cache — caches unchanged top-level Markdown
//! chunks across single-line edits on large documents with 100% full-parse equivalence,
//! zero `unsafe`, zero `HashMap`/`BTreeMap`, and bounded active-document memory.

use std::time::Instant;

use crate::core::compact_sort_by;
use crate::core::reader::{
    detect_format, parse_document_with_options, DocBlock, DocFormat, Document,
};
use crate::core::reader_markdown::{
    collect_link_defs, extract_frontmatter, is_closing_fence, is_indented_code, parse_atx_heading,
    parse_list_marker, parse_markdown_body_slice, parse_opening_fence, parse_setext_underline,
};
use crate::core::secret_shield::apply_secret_shield;

const TARGET_CHUNK_LINES: usize = 48;
const HEADING_SPLIT_MIN_LINES: usize = 16;

/// Telemetry counters for `IncrementalReaderCache` hits, misses, and chunk reuse.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub full_invalidations: u64,
    pub chunks_total: usize,
    pub chunks_reused: usize,
    pub chunks_reparsed: usize,
    pub last_parse_us: u64,
}

#[derive(Clone)]
struct CachedChunk {
    hash: u64,
    byte_len: usize,
    blocks: Vec<DocBlock>,
}

/// Chunk-level incremental AST cache for Markdown documents.
/// Non-Markdown formats delegate directly to `parse_document`.
#[derive(Default)]
pub struct IncrementalReaderCache {
    last_globals: Option<(u64, u64, bool)>,
    chunks: Vec<CachedChunk>,
    stats: CacheStats,
}

impl IncrementalReaderCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate(&mut self) {
        self.last_globals = None;
        self.chunks.clear();
    }

    pub fn stats(&self) -> CacheStats {
        self.stats
    }

    pub fn reset_stats(&mut self) {
        self.stats = CacheStats::default();
    }

    /// Incrementally parses `text` into a `Document`, reusing AST blocks for unchanged
    /// top-level Markdown chunks and shifting their `source_line` offsets cleanly.
    pub fn parse_document(&mut self, text: &str, filename: Option<&str>) -> Document {
        self.parse_document_with_options(text, filename, true)
    }

    /// Incrementally parses `text` with explicit Secret Shield control (`mask_secrets`).
    pub fn parse_document_with_options(
        &mut self,
        text: &str,
        filename: Option<&str>,
        mask_secrets: bool,
    ) -> Document {
        let start = Instant::now();
        let format = detect_format(filename, text);
        if format != DocFormat::Markdown {
            let doc = parse_document_with_options(text, filename, mask_secrets);
            self.stats.chunks_total = 0;
            self.stats.chunks_reused = 0;
            self.stats.chunks_reparsed = 0;
            self.stats.last_parse_us = start.elapsed().as_micros() as u64;
            return doc;
        }

        let (frontmatter, body, line_bias) = extract_frontmatter(text);
        let fm_hash = hash_frontmatter(&frontmatter);

        let lines: Vec<&str> = body
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        if body.contains("[^")
            && lines
                .iter()
                .any(|l| l.trim_start().starts_with("[^") && l.contains("]:"))
        {
            let doc = parse_document_with_options(text, filename, mask_secrets);
            self.stats.chunks_total = 1;
            self.stats.chunks_reused = 0;
            self.stats.chunks_reparsed = 1;
            self.stats.last_parse_us = start.elapsed().as_micros() as u64;
            return doc;
        }
        let defs = collect_link_defs(&lines);
        let defs_hash = hash_link_defs(&defs);
        let globals = (fm_hash, defs_hash, mask_secrets);

        if self.last_globals != Some(globals) {
            if self.last_globals.is_some() {
                self.stats.full_invalidations += 1;
            }
            self.chunks.clear();
            self.last_globals = Some(globals);
        }

        let ranges = split_safe_chunks(body, &lines);
        let mut blocks = Vec::new();
        if let Some(entries) = frontmatter {
            blocks.push(DocBlock::Frontmatter { entries });
        }

        let mut next_chunks: Vec<CachedChunk> = Vec::with_capacity(ranges.len());
        let mut reused = 0usize;
        let mut reparsed = 0usize;

        for chunk in &ranges {
            let slice = &body[chunk.byte_start..chunk.byte_end];
            let hash = fnv1a_64(slice.as_bytes());
            let key = (hash, slice.len());
            let abs_bias = line_bias + chunk.start_line;

            let mut chunk_blocks = if let Ok(idx) = self
                .chunks
                .binary_search_by_key(&key, |c| (c.hash, c.byte_len))
            {
                reused += 1;
                self.stats.hits += 1;
                let cached = &self.chunks[idx];
                next_chunks.push(cached.clone());
                cached.blocks.clone()
            } else {
                reparsed += 1;
                self.stats.misses += 1;
                let parsed = parse_markdown_body_slice(slice, 0, &defs);
                next_chunks.push(CachedChunk {
                    hash,
                    byte_len: slice.len(),
                    blocks: parsed.clone(),
                });
                parsed
            };

            if abs_bias > 0 {
                shift_blocks(&mut chunk_blocks, abs_bias);
            }
            blocks.append(&mut chunk_blocks);
        }

        compact_sort_by(&mut next_chunks, |a, b| {
            a.hash
                .cmp(&b.hash)
                .then_with(|| a.byte_len.cmp(&b.byte_len))
        });
        let mut deduped: Vec<CachedChunk> = Vec::with_capacity(next_chunks.len());
        for c in next_chunks {
            if deduped
                .last()
                .is_none_or(|p| p.hash != c.hash || p.byte_len != c.byte_len)
            {
                deduped.push(c);
            }
        }
        self.chunks = deduped;

        self.stats.chunks_total = ranges.len();
        self.stats.chunks_reused = reused;
        self.stats.chunks_reparsed = reparsed;
        self.stats.last_parse_us = start.elapsed().as_micros() as u64;

        let mut doc = Document {
            format: DocFormat::Markdown,
            blocks,
        };
        if mask_secrets {
            apply_secret_shield(&mut doc, true);
        }
        doc
    }
}

struct ChunkRange {
    byte_start: usize,
    byte_end: usize,
    start_line: usize,
}

fn split_safe_chunks(body: &str, lines: &[&str]) -> Vec<ChunkRange> {
    if body.is_empty() {
        return Vec::new();
    }
    let mut line_starts: Vec<usize> = Vec::with_capacity(lines.len() + 1);
    line_starts.push(0);
    for (idx, b) in body.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    if line_starts.len() <= lines.len() {
        line_starts.push(body.len());
    }

    let mut chunks = Vec::new();
    let mut chunk_start_line = 0usize;
    let mut in_fence: Option<(u8, usize)> = None;
    let mut in_math = false;

    for (idx, &line) in lines.iter().enumerate() {
        if let Some((fc, flen)) = in_fence {
            if is_closing_fence(line, fc, flen) {
                in_fence = None;
            }
            continue;
        }
        if let Some((fc, flen, _)) = parse_opening_fence(line) {
            in_fence = Some((fc, flen));
            continue;
        }
        if line.trim() == "$$" {
            if in_math {
                in_math = false;
            } else if lines[idx + 1..].iter().any(|l| l.trim() == "$$") {
                in_math = true;
            }
            continue;
        }
        if in_math || !line.trim().is_empty() {
            continue;
        }

        let lines_in_chunk = idx.saturating_sub(chunk_start_line) + 1;
        let next_non_blank = lines[idx + 1..]
            .iter()
            .find(|l| !l.trim().is_empty())
            .copied();
        let next_is_heading = next_non_blank.is_some_and(|l| parse_atx_heading(l).is_some());

        let want_split = lines_in_chunk >= TARGET_CHUNK_LINES
            || (next_is_heading && lines_in_chunk >= HEADING_SPLIT_MIN_LINES);
        if !want_split {
            continue;
        }

        let safe_next = match next_non_blank {
            None => true,
            Some(next) => {
                parse_list_marker(next).is_none()
                    && !is_indented_code(next)
                    && parse_setext_underline(next).is_none()
            }
        };
        if safe_next && idx + 1 < lines.len() {
            let byte_start = line_starts[chunk_start_line];
            let byte_end = line_starts[idx + 1];
            chunks.push(ChunkRange {
                byte_start,
                byte_end,
                start_line: chunk_start_line,
            });
            chunk_start_line = idx + 1;
        }
    }

    if chunk_start_line < lines.len() {
        let byte_start = line_starts[chunk_start_line];
        chunks.push(ChunkRange {
            byte_start,
            byte_end: body.len(),
            start_line: chunk_start_line,
        });
    }
    chunks
}

fn shift_blocks(blocks: &mut [DocBlock], delta: usize) {
    for blk in blocks {
        match blk {
            DocBlock::Heading { source_line, .. }
            | DocBlock::Paragraph { source_line, .. }
            | DocBlock::CodeBlock { source_line, .. }
            | DocBlock::Table { source_line, .. } => {
                *source_line += delta;
            }
            DocBlock::BlockQuote {
                blocks: inner,
                source_line,
                ..
            }
            | DocBlock::Alert {
                blocks: inner,
                source_line,
                ..
            } => {
                *source_line += delta;
                shift_blocks(inner, delta);
            }
            DocBlock::List { items } => {
                for item in items {
                    item.source_line += delta;
                }
            }
            DocBlock::MathBlock { source_line, .. } => {
                *source_line += delta;
            }
            DocBlock::ThematicBreak
            | DocBlock::Frontmatter { .. }
            | DocBlock::Badge { .. }
            | DocBlock::DiffLine { .. }
            | DocBlock::LogLine { .. } => {}
        }
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_frontmatter(fm: &Option<Vec<(String, String)>>) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    if let Some(entries) = fm {
        for (k, v) in entries {
            for &b in k.as_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
            h ^= 0xff;
            h = h.wrapping_mul(0x100000001b3);
            for &b in v.as_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn hash_link_defs(defs: &[(String, String)]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for (k, v) in defs {
        for &b in k.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xfe;
        h = h.wrapping_mul(0x100000001b3);
        for &b in v.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}
