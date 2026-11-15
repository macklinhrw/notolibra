//! Address-bar suggestions from history and bookmarks.
//!
//! Every word typed must appear in the page's address, its title, or a
//! bookmark note's title or tags (Firefox's "match anywhere"). Candidates come
//! from the frecency index in rank order, so a common query stops early;
//! the best few dozen are then re-ranked: a title starting with what's
//! typed counts double, and the most frecent page whose address starts
//! with it (`git` → `github.com`) goes first, as Firefox's autofill puts
//! it. With nothing typed, the most frecent pages come back (the top sites).

use crate::history::like_pattern;
use crate::store::{Result, Store};

/// Candidates re-ranked per query.
const CANDIDATES: usize = 60;

/// How much a title starting with the input counts over frecency alone
/// (a factor on the score).
const TITLE_PREFIX_BOOST: f64 = 2.;

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub url: String,
    /// A bookmark's title when it has one, else the page's.
    pub title: String,
    pub bookmarked: bool,
    pub icon: Option<i64>,
    /// The ranking value (log scale; larger first).
    pub rank: f64,
    /// Its address starts with what was typed (scheme and `www.` aside).
    pub address_match: bool,
}

impl Store {
    /// Up to `limit` suggestions for what's typed in the address bar.
    pub fn suggest(&self, input: &str, limit: usize) -> Result<Vec<Suggestion>> {
        let words: Vec<String> = input.split_whitespace().map(str::to_owned).collect();
        let mut sql = String::from(
            "SELECT p.url, p.title, p.icon_id, p.frecency,
                (SELECT b.title FROM bookmark_index b WHERE b.key = p.key AND b.title != ''),
                EXISTS (SELECT 1 FROM bookmark_index b WHERE b.key = p.key)
             FROM places p WHERE p.hidden = 0 AND p.frecency IS NOT NULL",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        for word in &words {
            values.push(like_pattern(word).into());
            let n = values.len();
            sql.push_str(&format!(
                " AND (p.url LIKE ?{n} ESCAPE '\\' OR p.title LIKE ?{n} ESCAPE '\\' OR EXISTS (SELECT 1 FROM bookmark_index b WHERE b.key = p.key AND (b.title LIKE ?{n} ESCAPE '\\' OR b.tags LIKE ?{n} ESCAPE '\\')))"
            ));
        }
        values.push((CANDIDATES.max(limit) as i64).into());
        sql.push_str(&format!(" ORDER BY p.frecency DESC LIMIT ?{}", values.len()));
        let connection = self.read();
        let mut statement = connection.prepare_cached(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, f64>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, bool>(5)?,
            ))
        })?;
        let typed = input.trim().to_lowercase();
        let mut suggestions = Vec::new();
        for row in rows {
            let (url, page_title, icon, frecency, bookmark_title, bookmarked) = row?;
            let title = bookmark_title.unwrap_or(page_title);
            let address_match = !typed.is_empty()
                && !typed.contains(' ')
                && (crate::url::strip_prefix(&url).to_lowercase().starts_with(&typed) || url.to_lowercase().starts_with(&typed));
            let boost = if !typed.is_empty() && title.to_lowercase().starts_with(&typed) { TITLE_PREFIX_BOOST } else { 1. };
            suggestions.push(Suggestion { url, title, bookmarked, icon, rank: frecency + f64::ln(boost), address_match });
        }
        suggestions.sort_by(|a, b| b.rank.total_cmp(&a.rank));
        // The best page whose address starts with the input leads.
        if let Some(first) = suggestions.iter().position(|s| s.address_match) {
            let lead = suggestions.remove(first);
            suggestions.insert(0, lead);
        }
        suggestions.truncate(limit);
        Ok(suggestions)
    }
}

#[cfg(test)]
mod tests {
    use crate::bookmarks::BookmarkRef;
    use crate::history::{Transition, Visit};
    use crate::store::Store;

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 1_792_000_000_000;

    fn visit(store: &Store, url: &str, title: &str, time: i64, transition: Transition) {
        store.record_visit(&Visit { url: url.into(), title: Some(title.into()), time, transition }).unwrap();
    }

    fn urls(store: &Store, input: &str) -> Vec<String> {
        store.suggest(input, 5).unwrap().into_iter().map(|s| s.url).collect()
    }

    #[test]
    fn ranks_by_frecency_and_matches_every_word() {
        let store = Store::in_memory().unwrap();
        visit(&store, "https://docs.rs/serde", "serde - Rust", NOW - 100 * DAY, Transition::Link);
        for i in 0..5 {
            visit(&store, "https://doc.rust-lang.org/std", "std - Rust", NOW - i * DAY, Transition::Link);
        }
        visit(&store, "https://www.rust-lang.org/", "Rust Programming Language", NOW - DAY, Transition::Typed);
        visit(&store, "https://example.com/", "Example", NOW, Transition::Link);
        assert_eq!(urls(&store, "rust"), ["https://www.rust-lang.org/", "https://doc.rust-lang.org/std", "https://docs.rs/serde"]);
        assert_eq!(urls(&store, "rust std"), ["https://doc.rust-lang.org/std"]);
        assert_eq!(urls(&store, "RUST serde"), ["https://docs.rs/serde"]);
        assert!(urls(&store, "nothing-like-it").is_empty());
        // Nothing typed: the top sites.
        assert_eq!(urls(&store, "").len(), 4);
    }

    #[test]
    fn an_address_starting_with_the_input_comes_first() {
        let store = Store::in_memory().unwrap();
        for i in 0..20 {
            visit(&store, "https://news.ycombinator.com/item?id=github", "Show HN: about github", NOW - i * 1000, Transition::Link);
        }
        visit(&store, "https://github.com/", "GitHub", NOW - 3 * DAY, Transition::Link);
        assert_eq!(urls(&store, "github")[0], "https://github.com/");
        assert_eq!(urls(&store, "git")[0], "https://github.com/");
    }

    #[test]
    fn bookmarks_match_by_their_titles_and_tags_and_rank_unvisited() {
        let store = Store::in_memory().unwrap();
        store
            .sync_bookmarks(&[BookmarkRef {
                url: "https://x.example/abc".into(),
                title: "Quarterly planning".into(),
                tags: vec!["work".into()],
                added: NOW,
            }])
            .unwrap();
        let found = store.suggest("planning", 5).unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].bookmarked);
        assert_eq!(found[0].title, "Quarterly planning");
        assert_eq!(urls(&store, "work"), ["https://x.example/abc"]);
    }

    #[test]
    fn hidden_places_are_never_suggested() {
        let store = Store::in_memory().unwrap();
        visit(&store, "https://a.com/redirect", "", NOW, Transition::Link);
        store.lock().execute("UPDATE places SET hidden = 1", []).unwrap();
        assert!(urls(&store, "a.com").is_empty());
    }

    #[test]
    fn fast_on_a_large_history() {
        let store = Store::in_memory().unwrap();
        {
            let mut connection = store.lock();
            let transaction = connection.transaction().unwrap();
            for i in 0..100_000i64 {
                let url = format!("https://site{}.example/page/{i}", i % 997);
                transaction
                    .execute(
                        "INSERT INTO places (guid, url, title, host, visit_count, last_visit, frecency) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
                        rusqlite::params![
                            format!("g{i}"),
                            url,
                            format!("Page number {i} about things"),
                            format!("site{}.example", i % 997),
                            NOW - i,
                            (i % 1000) as f64
                        ],
                    )
                    .unwrap();
            }
            transaction.commit().unwrap();
        }
        for input in ["site12", "page number", "zzz-no-match-anywhere", ""] {
            let started = std::time::Instant::now();
            let found = store.suggest(input, 8).unwrap();
            let elapsed = started.elapsed();
            eprintln!("suggest({input:?}) on 100,000 places: {} in {:.2} ms", found.len(), elapsed.as_secs_f64() * 1000.);
            // A no-match scans everything; it must still be quick.
            assert!(elapsed.as_millis() < 500, "{input}: {elapsed:?}");
        }
    }
}
