//! Pure-Rust fuzzy command matcher and MRU recent-files ring buffer.

/// Case-insensitive subsequence fuzzy scorer for Command Palette & Quick Open.
/// Empty queries match every candidate with score `0`. Higher scores rank first.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q_chars: Vec<char> = query
        .trim()
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if q_chars.is_empty() {
        return Some(0);
    }

    let c_chars: Vec<char> = candidate.chars().collect();
    let c_lower: Vec<char> = c_chars.iter().map(|c| c.to_ascii_lowercase()).collect();

    // Exact match bonus
    if q_chars == c_lower {
        return Some(10_000);
    }

    let mut score: i32 = 0;
    let mut qi = 0usize;
    let mut prev_match: Option<usize> = None;

    for (ci, &ch) in c_lower.iter().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            score += 10;
            if ci == 0 {
                score += 40;
            }
            if let Some(prev) = prev_match {
                if ci == prev + 1 {
                    score += 25;
                } else {
                    score -= ((ci - prev) as i32).min(12);
                }
            } else if ci == 0 {
                score += 20;
            }
            if ci > 0 {
                let before = c_chars[ci - 1];
                if matches!(before, ' ' | '-' | '_' | '/' | '\\' | '.')
                    || (before.is_ascii_lowercase() && c_chars[ci].is_ascii_uppercase())
                {
                    score += 30;
                }
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        // Mild preference for shorter candidates
        score -= (c_chars.len() as i32).min(120) / 4;
        Some(score)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFiles {
    entries: Vec<String>,
    max_entries: usize,
}

impl RecentFiles {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn push(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        let lower = trimmed.to_ascii_lowercase();
        self.entries.retain(|e| e.to_ascii_lowercase() != lower);
        self.entries.insert(0, trimmed.to_owned());
        self.entries.truncate(self.max_entries);
    }

    pub fn remove(&mut self, path: &str) {
        let lower = path.trim().to_ascii_lowercase();
        self.entries.retain(|e| e.to_ascii_lowercase() != lower);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn serialize(&self) -> String {
        self.entries.join("\n")
    }

    pub fn deserialize(raw: &str, max_entries: usize) -> Self {
        let mut rf = Self::new(max_entries);
        for line in raw.lines().rev() {
            rf.push(line);
        }
        rf
    }
}
