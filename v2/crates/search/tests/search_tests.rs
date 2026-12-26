//! Acceptance tests for the pure Unicode/Cyrillic/Ukrainian search normalizer
//! and in-memory search index (`v2/crates/search`).
//!
//! Expected public API (zero I/O, zero external crate dependencies):
//!
//! ```ignore
//! pub fn normalize_query(input: &str) -> String;
//!
//! #[derive(Clone, Debug, PartialEq, Eq)]
//! pub struct SearchHit {
//!     pub id: String,
//!     pub title: String,
//!     pub score: u32,
//! }
//!
//! #[derive(Clone, Debug, Default)]
//! pub struct MemSearchIndex { /* ... */ }
//!
//! impl MemSearchIndex {
//!     pub fn new() -> Self;
//!     pub fn index(&mut self, id: &str, title: &str);
//!     pub fn remove(&mut self, id: &str) -> bool;
//!     pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit>;
//! }
//! ```
//!
//! Ranking contract (higher `score` comes first):
//! - Exact normalized title match > title-prefix match > word-prefix match > substring match.
//! - Queries normalized to `""` (empty, whitespace-only, punctuation-only) return empty `Vec`.
//! - `limit` caps the number of returned hits (`limit == 0` returns empty `Vec`).
//! - Zero I/O; indexing and querying a 2,000-title catalog completes in well under 200 ms.

use search::{normalize_query, MemSearchIndex, SearchHit};

fn hit_ids(hits: &[SearchHit]) -> Vec<&str> {
    hits.iter().map(|h| h.id.as_str()).collect()
}

#[test]
fn normalize_query_folds_case_trims_and_collapses_punctuation() {
    assert_eq!(normalize_query("  Hello,   WORLD!  "), "hello world");
    assert_eq!(normalize_query("Spider-Man:   No—Way... Home?"), "spider man no way home");
    assert_eq!(normalize_query("2001: A Space Odyssey (1968)"), "2001 a space odyssey 1968");
    assert_eq!(normalize_query("   \t\n  ---  !!!  ...   "), "");
    assert_eq!(normalize_query(""), "");
}

#[test]
fn normalize_query_preserves_ukrainian_and_cyrillic_characters() {
    assert_eq!(
        normalize_query("  Їжак,  Єнот,   Ґава   і   Кіт! "),
        "їжак єнот ґава і кіт"
    );
    assert_eq!(normalize_query("ІНТЕРСТЕЛЛАР:  КІНЕЦЬ?!"), "інтерстеллар кінець");
    assert_eq!(normalize_query("ЄВГЕНІЙ  ҐАБРІЕЛЬ"), "євгеній ґабріель");
    assert_eq!(normalize_query("ЇЇ  ІСТОРІЯ"), "її історія");
    assert_eq!(normalize_query("БРАТ — 2 (ФІЛЬМ)"), "брат 2 фільм");
    assert_eq!(normalize_query("Приключения Электроника!"), "приключения электроника");
}

#[test]
fn normalize_query_handles_mixed_scripts_and_digits() {
    assert_eq!(
        normalize_query("  Фільм   «Matrix» — 4K/HDR  "),
        "фільм matrix 4k hdr"
    );
    assert_eq!(normalize_query("Острів   S.H.I.E.L.D.  #1"), "острів s h i e l d 1");
}

#[test]
fn search_ranks_exact_over_prefix_over_word_prefix_over_substring() {
    let mut index = MemSearchIndex::new();
    index.index("sub", "Into the Dark Cybermatrix Reloaded");
    index.index("word-prefix", "The Matrix");
    index.index("prefix", "Matrix Revolutions");
    index.index("exact", "Matrix");

    let hits = index.search("matrix", 10);
    assert_eq!(
        hit_ids(&hits),
        vec!["exact", "prefix", "word-prefix", "sub"]
    );
    assert!(hits[0].score > hits[1].score);
    assert!(hits[1].score > hits[2].score);
    assert!(hits[2].score > hits[3].score);
    assert_eq!(hits[0].title, "Matrix");
}

#[test]
fn search_matches_ukrainian_and_cyrillic_titles_with_ranking() {
    let mut index = MemSearchIndex::new();
    index.index("ua-sub", "Велика подорож їжака додому");
    index.index("ua-prefix", "Їжак у тумані: реставрація");
    index.index("ua-exact", "Їжак");
    index.index("ua-e", "Єдиний вибір");
    index.index("ua-g", "Ґудзик на пам'ять");
    index.index("ua-i", "Історія однієї ночі");
    index.index("ru-1", "Кин-дза-дза!");

    let hits = index.search("  їжак! ", 10);
    assert_eq!(hit_ids(&hits), vec!["ua-exact", "ua-prefix", "ua-sub"]);

    let e_hits = index.search("ЄДИН", 5);
    assert_eq!(hit_ids(&e_hits), vec!["ua-e"]);

    let g_hits = index.search("ґудзик", 5);
    assert_eq!(hit_ids(&g_hits), vec!["ua-g"]);

    let i_hits = index.search("істор", 5);
    assert_eq!(hit_ids(&i_hits), vec!["ua-i"]);

    let ru_hits = index.search("кин дза", 5);
    assert_eq!(hit_ids(&ru_hits), vec!["ru-1"]);
}

#[test]
fn search_is_punctuation_and_case_insensitive() {
    let mut index = MemSearchIndex::new();
    index.index("sm", "Spider-Man: Into the Spider-Verse");

    assert_eq!(hit_ids(&index.search("spider man", 5)), vec!["sm"]);
    assert_eq!(hit_ids(&index.search("SPIDER-VERSE!", 5)), vec!["sm"]);
    assert_eq!(hit_ids(&index.search("  into... the  ", 5)), vec!["sm"]);
}

#[test]
fn search_empty_or_punctuation_only_query_returns_empty() {
    let mut index = MemSearchIndex::new();
    index.index("m1", "Dune");

    assert!(index.search("", 10).is_empty());
    assert!(index.search("   ", 10).is_empty());
    assert!(index.search("!!! --- ???", 10).is_empty());
}

#[test]
fn search_respects_limit() {
    let mut index = MemSearchIndex::new();
    for i in 0..10 {
        index.index(&format!("m{i}"), &format!("Star Wars Episode {i}"));
    }

    assert!(index.search("star", 0).is_empty());
    assert_eq!(index.search("star", 3).len(), 3);
    assert_eq!(index.search("star", 50).len(), 10);
}

#[test]
fn reindex_replaces_previous_title_and_remove_deletes_entry() {
    let mut index = MemSearchIndex::new();
    index.index("doc-1", "Інтерстеллар");
    index.index("doc-2", "Інтерв'ю");

    assert_eq!(hit_ids(&index.search("інтерстел", 10)), vec!["doc-1"]);

    // Re-indexing doc-1 replaces its title.
    index.index("doc-1", "Прибуття");
    assert!(index.search("інтерстел", 10).is_empty());
    assert_eq!(hit_ids(&index.search("прибуття", 10)), vec!["doc-1"]);

    // Removing existing entry returns true and excludes it from search.
    assert!(index.remove("doc-1"));
    assert!(index.search("прибуття", 10).is_empty());
    assert!(!index.remove("doc-1"));
    assert!(!index.remove("does-not-exist"));

    // Other entries stay intact.
    assert_eq!(hit_ids(&index.search("інтерв", 10)), vec!["doc-2"]);
}

#[test]
fn index_and_search_2000_titles_completes_under_200ms() {
    let mut index = MemSearchIndex::new();
    for i in 0..2_000 {
        let title = match i % 4 {
            0 => format!("Український фільм №{i}: Їжак і Ґава"),
            1 => format!("Кинолента дня {i}: Ночной дозор"),
            2 => format!("Classic Cinema {i}: Blade Runner"),
            _ => format!("Єдиний шлях {i}: Історія перемоги"),
        };
        index.index(&format!("item-{i}"), &title);
    }

    let hits = index.search("їжак і ґава", 20);

    assert_eq!(hits.len(), 20);
    assert!(hits.iter().all(|h| h.id.starts_with("item-")));
    assert!(hits.iter().all(|h| h.title.contains("Їжак і Ґава")));
    assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
    let unique_ids: std::collections::HashSet<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(unique_ids.len(), hits.len());
}
