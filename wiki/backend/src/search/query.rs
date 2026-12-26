//! Finding passages: by words with SQLite's full-text search, and by meaning by comparing the
//! query's vector with every passage's, which is quick enough for tens of thousands.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use brxsys_embedding_provider_api::Kind;
use futures_util::TryStreamExt;
use serde::Serialize;
use sqlx::{FromRow, SqliteConnection};

use super::index::{Index, Pages, indexes, similarity};
use crate::{AppState, pages::PageRef};

/// How many passages each way of searching gives to the combined list.
const CANDIDATES: usize = 50;
/// Of one page, in a search's results.
const MAX_PER_PAGE: usize = 3;
/// Reciprocal rank fusion's usual constant: how little the first few places differ.
const RRF_K: f64 = 60.0;
/// The longest query, in characters, and the most words of it that are looked for.
const MAX_QUERY: usize = 500;
const MAX_WORDS: usize = 32;
/// The longest snippet, in characters.
const MAX_SNIPPET: usize = 240;
/// After a query couldn't be embedded, the next ones don't wait for the provider for this long.
const PAUSE: Duration = Duration::from_secs(10);

#[derive(Serialize)]
pub struct Found {
    pub results: Vec<Hit>,
    /// Whether they were searched by meaning too.
    pub by_meaning: bool,
    /// Why not, when a model is chosen.
    pub problem: Option<String>,
}

#[derive(Serialize)]
pub struct Hit {
    pub page_id: i64,
    /// The page's.
    pub title: String,
    /// The passage's; none for what's before the page's first one.
    pub heading: Option<String>,
    /// The pages it's under, from the top.
    pub path: Vec<PageRef>,
    pub snippet: String,
    /// All of the passage, for the agent's tool: it's as long as fits a model.
    #[serde(skip)]
    pub passage: String,
    /// To the heading, as pages link to each other.
    pub link: String,
}

#[derive(FromRow)]
struct Row {
    id: i64,
    page_id: i64,
    anchor: Option<String>,
    headings: String,
    body: String,
    /// What's around the words that were found in it, if that says more than its start.
    #[sqlx(default)]
    around: Option<String>,
}

pub async fn search(state: &AppState, query: &str, limit: usize) -> sqlx::Result<Found> {
    let query: String = query
        .chars()
        .map(|char| if char.is_control() { ' ' } else { char })
        .take(MAX_QUERY)
        .collect();
    let query = query.trim();
    if query.is_empty() {
        return Ok(Found {
            results: Vec::new(),
            by_meaning: false,
            problem: None,
        });
    }

    let mut asked = ask(state, query).await?;
    let mut tx = state.db.begin().await?;
    let mut index = active(&mut tx).await?;
    if index.id != asked.index {
        // Another index took over while the query was embedded for the old one.
        drop(tx);
        asked = ask(state, query).await?;
        tx = state.db.begin().await?;
        index = active(&mut tx).await?;
    }
    let vector = asked.vector.filter(|_| index.id == asked.index);

    let words = by_words(&mut tx, index.id, query).await?;
    let meaning = match &vector {
        Some(vector) => by_meaning(&mut tx, index.id, vector).await?,
        None => Vec::new(),
    };
    let order = combine(
        &words.iter().map(|(row, share)| (row.id, *share)).collect::<Vec<_>>(),
        &meaning,
    );
    let mut rows: HashMap<i64, Row> = HashMap::new();
    let missing: Vec<i64> = {
        let known: HashSet<i64> = words.iter().map(|(row, _)| row.id).collect();
        meaning.into_iter().filter(|id| !known.contains(id)).collect()
    };
    for (row, _) in words {
        rows.insert(row.id, row);
    }
    let others: Vec<Row> = sqlx::query_as(
        "SELECT id, page_id, anchor, headings, body FROM passages
         WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&missing).unwrap_or_default())
    .fetch_all(&mut *tx)
    .await?;
    rows.extend(others.into_iter().map(|row| (row.id, row)));

    let pages = Pages::load(&mut tx).await?;
    // Typing a page's name goes to that page, before the passages in it and about it.
    let named = |id: &i64| {
        rows.get(id).is_some_and(|row| {
            let title = pages.title(row.page_id).unwrap_or_default();
            row.anchor.is_none() && title.to_lowercase().starts_with(&query.to_lowercase())
        })
    };
    let (named, others): (Vec<i64>, Vec<i64>) = order.into_iter().partition(named);
    let mut results = Vec::new();
    let mut per_page: HashMap<i64, Vec<Option<String>>> = HashMap::new();
    for row in named.into_iter().chain(others).filter_map(|id| rows.remove(&id)) {
        if results.len() == limit {
            break;
        }
        // Deleted, and not yet out of the index.
        let Some(title) = pages.title(row.page_id) else {
            continue;
        };
        let shown = per_page.entry(row.page_id).or_default();
        // The parts of one long section are one place to go to.
        if shown.len() == MAX_PER_PAGE || shown.contains(&row.anchor) {
            continue;
        }
        shown.push(row.anchor.clone());
        results.push(Hit {
            page_id: row.page_id,
            title: title.to_owned(),
            heading: row.anchor.as_ref().and(row.headings.lines().last()).map(str::to_owned),
            path: pages.path(row.page_id),
            snippet: snippet(row.around.as_deref().unwrap_or(&row.body)),
            passage: row.body,
            link: link(row.page_id, row.anchor.as_deref()),
        });
    }
    Ok(Found {
        results,
        by_meaning: vector.is_some(),
        problem: asked.problem,
    })
}

async fn active(conn: &mut SqliteConnection) -> sqlx::Result<Index> {
    let first = indexes(conn).await?.into_iter().next();
    first.ok_or(sqlx::Error::RowNotFound)
}

/// The query's vector for the index that was active then.
struct Asked {
    index: i64,
    vector: Option<Vec<f32>>,
    problem: Option<String>,
}

async fn ask(state: &AppState, query: &str) -> sqlx::Result<Asked> {
    let index = active(&mut *state.db.acquire().await?).await?;
    let mut asked = Asked {
        index: index.id,
        vector: None,
        problem: None,
    };
    let Some(model) = index.model() else {
        return Ok(asked);
    };
    let failed = state.search.failed.lock().unwrap().clone();
    if let Some((at, why)) = failed
        && at.elapsed() < PAUSE
    {
        asked.problem = Some(why);
        return Ok(asked);
    }
    let answer = state
        .search
        .providers
        .embed(
            &model.provider,
            &model.id,
            model.dimensions,
            Kind::Query,
            vec![query.to_owned()],
        )
        .await;
    match answer {
        Ok(mut vectors) => {
            *state.search.failed.lock().unwrap() = None;
            asked.vector = vectors.pop();
        }
        Err(why) => {
            tracing::warn!(why, "searching only by words");
            *state.search.failed.lock().unwrap() = Some((Instant::now(), why.clone()));
            asked.problem = Some(why);
        }
    }
    Ok(asked)
}

/// What's looked for, for SQLite: the query's words, each quoted. One with punctuation in it (a
/// name, a command, a path) is found as a whole. The last one may still be being typed.
fn terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word = word.trim_matches(|char: char| !char.is_alphanumeric());
        if word.is_empty() {
            continue;
        }
        let term = format!("\"{}\"", word.replace('"', "\"\""));
        if !terms.contains(&term) {
            terms.push(term);
        }
    }
    terms.truncate(MAX_WORDS);
    if let Some(last) = terms.last_mut() {
        last.push('*');
    }
    terms
}

/// The passages with any of the query's words, the best first, each with how much of the query it
/// has: from 0 to 1, where rare words count for more than common ones.
async fn by_words(
    conn: &mut SqliteConnection,
    index: i64,
    query: &str,
) -> sqlx::Result<Vec<(Row, f64)>> {
    let terms = terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    // What the best passage could score: SQLite's bm25 for one that has every word about once.
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM passages")
        .fetch_one(&mut *conn)
        .await?;
    let mut best = 0.0;
    for term in &terms {
        let with: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM passages_fts WHERE passages_fts MATCH ?")
                .bind(term)
                .fetch_one(&mut *conn)
                .await?;
        let (total, with) = (total as f64, with as f64);
        best += ((total - with + 0.5) / (with + 0.5)).ln().max(1e-6);
    }

    #[derive(FromRow)]
    struct Scored {
        #[sqlx(flatten)]
        row: Row,
        score: f64,
    }
    // A word in a title or heading says more about the passage than one in its text. `CROSS JOIN`
    // has SQLite search first: it would rather go through the index's passages, searching anew for
    // each of them, which takes many seconds.
    let rows: Vec<Scored> = sqlx::query_as(
        "SELECT p.id, p.page_id, p.anchor, p.headings, p.body,
             snippet(passages_fts, 3, '', '', '…', 40) AS around,
             -bm25(passages_fts, 6.0, 1.0, 4.0, 1.0) AS score
         FROM passages_fts CROSS JOIN passages p ON p.id = passages_fts.rowid
         WHERE passages_fts MATCH ? AND p.index_id = ? ORDER BY score DESC, p.id LIMIT ?",
    )
    .bind(terms.join(" OR "))
    .bind(index)
    .bind(CANDIDATES as i64)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|Scored { mut row, score }| {
            // A word in a long passage scores about half of one in a short one, and is there too.
            let share = (2.0 * score / best).clamp(0.0, 1.0);
            // Around a question's `the`, the text says nothing about why it was found.
            if share <= 0.5 {
                row.around = None;
            }
            (row, share)
        })
        .collect())
}

/// The passages closest to the query's vector, the closest first.
async fn by_meaning(
    conn: &mut SqliteConnection,
    index: i64,
    query: &[f32],
) -> sqlx::Result<Vec<i64>> {
    let mut rows =
        sqlx::query_as::<_, (i64, Vec<u8>)>("SELECT passage_id, vector FROM vectors WHERE index_id = ?")
            .bind(index)
            .fetch(conn);
    let mut closest: Vec<(f32, i64)> = Vec::with_capacity(CANDIDATES + 1);
    while let Some((id, vector)) = rows.try_next().await? {
        let alike = similarity(&vector, query);
        if closest.len() == CANDIDATES && closest.last().is_some_and(|(last, _)| *last >= alike) {
            continue;
        }
        let at = closest.partition_point(|(other, _)| *other >= alike);
        closest.insert(at, (alike, id));
        closest.truncate(CANDIDATES);
    }
    Ok(closest.into_iter().map(|(_, id)| id).collect())
}

/// Reciprocal rank fusion: what's high in either list, and best in both, comes first. Passages
/// found by words count by how much of the query they have, so that a question's `the` and `is`
/// don't lift those that have nothing else of it.
fn combine(words: &[(i64, f64)], meaning: &[i64]) -> Vec<i64> {
    let mut scores: Vec<(i64, f64)> = Vec::new();
    let mut places: HashMap<i64, usize> = HashMap::new();
    let ranked = words
        .iter()
        .enumerate()
        .map(|(rank, (id, share))| (rank, *id, share * share))
        .chain(meaning.iter().enumerate().map(|(rank, id)| (rank, *id, 1.0)));
    for (rank, id, weight) in ranked {
        let score = weight / (RRF_K + rank as f64 + 1.0);
        let place = *places.entry(id).or_insert_with(|| {
            scores.push((id, 0.0));
            scores.len() - 1
        });
        scores[place].1 += score;
    }
    // Stable: with the same score, what was found by words stays first.
    scores.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    scores.into_iter().map(|(id, _)| id).collect()
}

/// A text on one line, cut at a word.
fn snippet(text: &str) -> String {
    let mut snippet = String::new();
    let mut length = 0;
    for word in text.split_whitespace() {
        let more = word.chars().count() + 1;
        if length + more > MAX_SNIPPET {
            if snippet.is_empty() {
                snippet = word.chars().take(MAX_SNIPPET).collect();
            }
            if !snippet.ends_with('…') {
                snippet.push('…');
            }
            break;
        }
        if !snippet.is_empty() {
            snippet.push(' ');
        }
        snippet.push_str(word);
        length += more;
    }
    snippet
}

/// `#/page/<id>?at=<heading>`, as `frontend/src/links.ts` reads it.
fn link(page: i64, anchor: Option<&str>) -> String {
    let mut link = format!("#/page/{page}");
    if let Some(anchor) = anchor {
        link.push_str("?at=");
        for byte in anchor.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_".contains(&byte) {
                link.push(char::from(byte));
            } else {
                link.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_both_lists() {
        // Found both ways beats the first of either.
        assert_eq!(combine(&[(1, 1.0), (2, 1.0)], &[3, 2]), [2, 1, 3]);
        // One list alone keeps its order.
        assert_eq!(combine(&[], &[5, 4]), [5, 4]);
        assert_eq!(combine(&[(5, 0.9), (4, 0.2)], &[]), [5, 4]);
        // With only the question's common words, a passage doesn't pass the closest one.
        let meaning: Vec<i64> = (10..40).collect();
        assert_eq!(combine(&[(39, 0.3)], &meaning)[0], 10);
        assert_eq!(combine(&[(39, 1.0)], &meaning)[0], 39);
    }

    #[test]
    fn looks_for_words_whatever_they_have_in_them() {
        assert_eq!(
            terms("where's  BRXSYS_API_TOKEN? \"up -d\" - the the"),
            ["\"where's\"", "\"BRXSYS_API_TOKEN\"", "\"up\"", "\"d\"", "\"the\"*"]
        );
        assert_eq!(terms("a\"b"), ["\"a\"\"b\"*"]);
        assert!(terms("?! --").is_empty());
    }

    #[test]
    fn snippets_and_links() {
        assert_eq!(snippet("  a\n\n b "), "a b");
        let long = snippet(&"word ".repeat(100));
        assert!(long.ends_with("word…") && long.chars().count() <= MAX_SNIPPET);
        assert_eq!(snippet(&"x".repeat(1000)).chars().count(), MAX_SNIPPET + 1);
        assert_eq!(link(3, None), "#/page/3");
        assert_eq!(link(3, Some("tükör-1")), "#/page/3?at=t%C3%BCk%C3%B6r-1");
    }
}
