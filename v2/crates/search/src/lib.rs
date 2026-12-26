//! Pure Unicode/Cyrillic/Ukrainian search normalizer and in-memory search index.
//!
//! Zero I/O and zero external crate dependencies.

use std::collections::HashMap;

const SCORE_EXACT: u32 = 1_000;
const SCORE_PREFIX: u32 = 800;
const SCORE_WORD_PREFIX: u32 = 600;
const SCORE_SUBSTRING: u32 = 400;

/// Normalizes a query or title string for case- and punctuation-insensitive search.
///
/// - Lowercases all Unicode alphanumeric characters (preserving Ukrainian `ї`, `є`, `ґ`, `і`
///   and Cyrillic characters).
/// - Collapses whitespace and punctuation runs into single ASCII spaces.
/// - Trims leading and trailing separators.
pub fn normalize_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;

    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            pending_space = false;
        } else {
            pending_space = true;
        }
    }

    out
}

/// A single ranked search result returned by [`MemSearchIndex::search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub score: u32,
}

#[derive(Clone, Debug)]
struct IndexEntry {
    title: String,
    normalized_title: String,
}

/// In-memory ranked search index backed by normalized Unicode titles.
#[derive(Clone, Debug, Default)]
pub struct MemSearchIndex {
    entries: HashMap<String, IndexEntry>,
}

impl MemSearchIndex {
    /// Creates an empty in-memory search index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces an entry identified by `id` with the given `title`.
    pub fn index(&mut self, id: &str, title: &str) {
        let entry = IndexEntry {
            title: title.to_owned(),
            normalized_title: normalize_query(title),
        };
        self.entries.insert(id.to_owned(), entry);
    }

    /// Removes the entry with the given `id`, returning `true` if it existed.
    pub fn remove(&mut self, id: &str) -> bool {
        self.entries.remove(id).is_some()
    }

    /// Searches indexed titles matching `query`, returning up to `limit` hits
    /// ordered from highest to lowest score (ties broken deterministically by `id`).
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        if limit == 0 {
            return Vec::new();
        }

        let norm_query = normalize_query(query);
        if norm_query.is_empty() {
            return Vec::new();
        }

        let mut hits = Vec::new();
        for (id, entry) in &self.entries {
            if let Some(score) = score_match(&entry.normalized_title, &norm_query) {
                hits.push(SearchHit {
                    id: id.clone(),
                    title: entry.title.clone(),
                    score,
                });
            }
        }

        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
        hits.truncate(limit);
        hits
    }
}

fn score_match(norm_title: &str, norm_query: &str) -> Option<u32> {
    if norm_title == norm_query {
        Some(SCORE_EXACT)
    } else if norm_title.starts_with(norm_query) {
        Some(SCORE_PREFIX)
    } else if has_word_prefix(norm_title, norm_query) {
        Some(SCORE_WORD_PREFIX)
    } else if norm_title.contains(norm_query) {
        Some(SCORE_SUBSTRING)
    } else {
        None
    }
}

fn has_word_prefix(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(' ') {
        let word_start = start + rel + 1;
        if haystack[word_start..].starts_with(needle) {
            return true;
        }
        start = word_start;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_prefix_detects_match_overlapping_earlier_substring() {
        let mut index = MemSearchIndex::new();
        index.index("overlap", "Bla La La");
        index.index("plain-word", "Foo La La");

        let hits = index.search("la la", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "overlap");
        assert_eq!(hits[0].score, SCORE_WORD_PREFIX);
        assert_eq!(hits[1].id, "plain-word");
        assert_eq!(hits[1].score, SCORE_WORD_PREFIX);
    }
}
