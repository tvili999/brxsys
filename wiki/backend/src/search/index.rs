//! Keeping the indexes up to date with the pages, in the background: one task splits the pages that
//! changed, others have the new passages embedded. What's to be done is always told from the
//! database, so they go on where they were after a restart.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use brxsys_embedding_provider_api::{Kind, Model};
use serde::Serialize;
use sqlx::{FromRow, Sqlite, SqliteConnection, Transaction};
use tokio::sync::{Notify, broadcast::error::TryRecvError};

use super::split::{Passage, split, text_for_model};
use crate::{AppState, pages::PageRef};

/// How many passages are embedded in one request: few enough that a change made meanwhile doesn't
/// wait long for its turn.
const BATCH: i64 = 16;
/// How long to wait before asking a provider again that failed, doubled each time.
const RETRY_FIRST: Duration = Duration::from_secs(2);
const RETRY_LAST: Duration = Duration::from_secs(30);
/// What pages are split for without a model.
const WORDS_TOKENS: i64 = 512;

#[derive(FromRow, Clone, Debug)]
pub struct Index {
    pub id: i64,
    pub active: bool,
    #[sqlx(flatten)]
    model: ModelColumns,
}

#[derive(FromRow, Clone, Debug)]
struct ModelColumns {
    provider: Option<String>,
    model: Option<String>,
    model_name: Option<String>,
    dimensions: Option<i64>,
    max_tokens: Option<i64>,
}

/// The model an index is for.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct IndexModel {
    /// The package it's from.
    pub provider: String,
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub dimensions: usize,
}

impl Index {
    pub fn model(&self) -> Option<IndexModel> {
        let columns = self.model.clone();
        Some(IndexModel {
            provider: columns.provider?,
            id: columns.model?,
            name: columns.model_name?,
            dimensions: usize::try_from(columns.dimensions?).ok()?,
        })
    }

    fn max_tokens(&self) -> usize {
        usize::try_from(self.model.max_tokens.unwrap_or(WORDS_TOKENS)).unwrap_or(0)
    }
}

/// The active index first, then the one that's to replace it, if any.
pub async fn indexes(conn: &mut SqliteConnection) -> sqlx::Result<Vec<Index>> {
    sqlx::query_as("SELECT * FROM search_indexes ORDER BY active DESC")
        .fetch_all(conn)
        .await
}

/// Every page but the deleted ones, and those under them.
pub struct Pages(HashMap<i64, Listed>);

#[derive(FromRow)]
struct Listed {
    id: i64,
    parent_id: Option<i64>,
    title: String,
    version: i64,
}

impl Pages {
    pub async fn load(conn: &mut SqliteConnection) -> sqlx::Result<Self> {
        let rows: Vec<Listed> =
            sqlx::query_as("SELECT id, parent_id, title, version FROM pages WHERE deleted_at IS NULL")
                .fetch_all(conn)
                .await?;
        let mut children: HashMap<Option<i64>, Vec<Listed>> = HashMap::new();
        for page in rows {
            children.entry(page.parent_id).or_default().push(page);
        }
        let mut pages = HashMap::new();
        let mut next = children.remove(&None).unwrap_or_default();
        while let Some(page) = next.pop() {
            next.extend(children.remove(&Some(page.id)).unwrap_or_default());
            pages.insert(page.id, page);
        }
        Ok(Self(pages))
    }

    pub fn title(&self, id: i64) -> Option<&str> {
        self.0.get(&id).map(|page| page.title.as_str())
    }

    /// The pages a page is under, from the top.
    pub fn path(&self, id: i64) -> Vec<PageRef> {
        let mut path = Vec::new();
        let mut page = self.0.get(&id);
        while let Some(above) = page.and_then(|page| self.0.get(&page.parent_id?)) {
            path.push(PageRef {
                id: above.id,
                title: above.title.clone(),
            });
            page = Some(above);
        }
        path.reverse();
        path
    }

    fn path_text(&self, id: i64) -> String {
        let titles: Vec<String> = self.path(id).into_iter().map(|page| page.title).collect();
        titles.join(" / ")
    }
}

/// The pages that aren't in an index as they are now, the deleted ones that still are included.
pub async fn outdated(
    conn: &mut SqliteConnection,
    index: i64,
    pages: &Pages,
) -> sqlx::Result<Vec<i64>> {
    let rows: Vec<(i64, i64, String, String)> =
        sqlx::query_as("SELECT page_id, version, title, path FROM search_pages WHERE index_id = ?")
            .bind(index)
            .fetch_all(conn)
            .await?;
    let mut indexed: HashMap<i64, _> = rows
        .into_iter()
        .map(|(id, version, title, path)| (id, (version, title, path)))
        .collect();
    let mut outdated = Vec::new();
    for page in pages.0.values() {
        let now = (page.version, page.title.clone(), pages.path_text(page.id));
        if indexed.remove(&page.id) != Some(now) {
            outdated.push(page.id);
        }
    }
    outdated.extend(indexed.into_keys());
    // As they were made, not in the map's order.
    outdated.sort_unstable();
    Ok(outdated)
}

async fn write(state: &AppState) -> sqlx::Result<Transaction<'static, Sqlite>> {
    state.db.begin_with("BEGIN IMMEDIATE").await
}

/// Splits what changed in the pages since the last time, for every index.
pub async fn sync(state: &AppState) -> sqlx::Result<()> {
    let mut conn = state.db.acquire().await?;
    let pages = Pages::load(&mut conn).await?;
    let mut work = Vec::new();
    for index in indexes(&mut conn).await? {
        for page in outdated(&mut conn, index.id, &pages).await? {
            work.push((index.id, page));
        }
    }
    drop(conn);
    // A transaction each, so nobody's save waits for all of them.
    for (index, page) in work {
        sync_page(state, index, page, &pages).await?;
    }
    Ok(())
}

/// Brings one page up to date in an index. Passages that are still in it keep their vectors.
/// `pages` can be older than the page: then the change that came since is still to be synced, and
/// does the rest.
async fn sync_page(state: &AppState, index: i64, page: i64, pages: &Pages) -> sqlx::Result<()> {
    let mut tx = write(state).await?;
    let index: Option<Index> = sqlx::query_as("SELECT * FROM search_indexes WHERE id = ?")
        .bind(index)
        .fetch_optional(&mut *tx)
        .await?;
    // Another model was chosen meanwhile.
    let Some(index) = index else { return Ok(()) };

    let row: Option<(String, i64, String)> =
        sqlx::query_as("SELECT content, version, title FROM pages WHERE id = ?")
            .bind(page)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((content, version, title)) = row.filter(|_| pages.title(page).is_some()) else {
        for table in [
            "DELETE FROM passages WHERE index_id = ? AND page_id = ?",
            "DELETE FROM search_pages WHERE index_id = ? AND page_id = ?",
        ] {
            sqlx::query(table)
                .bind(index.id)
                .bind(page)
                .execute(&mut *tx)
                .await?;
        }
        return tx.commit().await;
    };
    let path = pages.path_text(page);

    #[derive(FromRow)]
    struct Old {
        id: i64,
        anchor: Option<String>,
        title: String,
        path: String,
        headings: String,
        body: String,
    }
    let rows: Vec<Old> = sqlx::query_as(
        "SELECT id, anchor, title, path, headings, body FROM passages
         WHERE index_id = ? AND page_id = ? ORDER BY id DESC",
    )
    .bind(index.id)
    .bind(page)
    .fetch_all(&mut *tx)
    .await?;
    // By their text; the same text twice is two passages.
    type Kept = (i64, Option<String>, bool);
    let mut old: HashMap<(String, String), Vec<Kept>> = HashMap::new();
    for row in rows {
        let same_place = row.title == title && row.path == path;
        old.entry((row.headings, row.body))
            .or_default()
            .push((row.id, row.anchor, same_place));
    }

    for Passage {
        anchor,
        headings,
        body,
    } in split(&content, index.max_tokens())
    {
        let key = (headings, body);
        let Some((id, old_anchor, same_place)) = old.get_mut(&key).and_then(Vec::pop) else {
            sqlx::query(
                "INSERT INTO passages (index_id, page_id, anchor, title, path, headings, body)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(index.id)
            .bind(page)
            .bind(&anchor)
            .bind(&title)
            .bind(&path)
            .bind(&key.0)
            .bind(&key.1)
            .execute(&mut *tx)
            .await?;
            continue;
        };
        if old_anchor != anchor {
            sqlx::query("UPDATE passages SET anchor = ? WHERE id = ?")
                .bind(&anchor)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        if !same_place {
            sqlx::query("UPDATE passages SET title = ?, path = ? WHERE id = ?")
                .bind(&title)
                .bind(&path)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE vectors SET stale = 1 WHERE passage_id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    }
    for (id, ..) in old.into_values().flatten() {
        sqlx::query("DELETE FROM passages WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "INSERT OR REPLACE INTO search_pages (index_id, page_id, version, title, path)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(index.id)
    .bind(page)
    .bind(version)
    .bind(&title)
    .bind(&path)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// How many of an index's passages have their vectors, and how many are to have one. Those without a
/// text (a page or a heading with only others under it) aren't: a name alone is close to about any
/// question for a small model. They're found by their words.
pub async fn progress(conn: &mut SqliteConnection, index: i64) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM vectors WHERE index_id = ?1 AND NOT stale),
                (SELECT COUNT(*) FROM passages WHERE index_id = ?1 AND body != '')",
    )
    .bind(index)
    .fetch_one(conn)
    .await
}

/// Embeds the next passages of an index; false when none is left.
async fn embed_some(state: &AppState, index: &Index, model: &IndexModel) -> Result<bool, String> {
    #[derive(FromRow)]
    struct Pending {
        id: i64,
        title: String,
        path: String,
        headings: String,
        body: String,
    }
    // Those that can't be found by meaning at all yet go first.
    let pending: Vec<Pending> = sqlx::query_as(
        "SELECT p.id, p.title, p.path, p.headings, p.body
         FROM passages p LEFT JOIN vectors v ON v.passage_id = p.id
         WHERE p.index_id = ? AND p.body != '' AND (v.passage_id IS NULL OR v.stale)
         ORDER BY v.passage_id IS NOT NULL, p.id LIMIT ?",
    )
    .bind(index.id)
    .bind(BATCH)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;
    if pending.is_empty() {
        return Ok(false);
    }
    let texts = pending
        .iter()
        .map(|p| text_for_model(&p.path, &p.title, &p.headings, &p.body, index.max_tokens()))
        .collect();
    let vectors = state
        .search
        .providers
        .embed(
            &model.provider,
            &model.id,
            model.dimensions,
            Kind::Passage,
            texts,
        )
        .await?;

    let store = async {
        let mut tx = write(state).await?;
        for (passage, vector) in pending.iter().zip(vectors) {
            // Unless it's gone since, or its page has another name or place.
            sqlx::query(
                "INSERT OR REPLACE INTO vectors (passage_id, index_id, vector)
                 SELECT id, index_id, ? FROM passages WHERE id = ? AND title = ? AND path = ?",
            )
            .bind(to_bytes(&vector))
            .bind(passage.id)
            .bind(&passage.title)
            .bind(&passage.path)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    };
    store.await.map_err(internal)?;
    Ok(true)
}

fn internal(err: sqlx::Error) -> String {
    tracing::error!(%err, "couldn't use the search index");
    "the wiki couldn't use its database".into()
}

fn to_bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

/// How alike a stored vector and a query's are: both are normalized.
pub fn similarity(stored: &[u8], query: &[f32]) -> f32 {
    stored
        .as_chunks::<4>()
        .0
        .iter()
        .zip(query)
        .map(|(bytes, value)| f32::from_le_bytes(*bytes) * value)
        .sum()
}

/// Puts the new index in the active one's place, once every page is in it.
async fn replace_active(state: &AppState, new: &Index) -> sqlx::Result<()> {
    let mut tx = write(state).await?;
    let still = indexes(&mut tx)
        .await?
        .iter()
        .any(|index| index.id == new.id && !index.active);
    let pages = Pages::load(&mut tx).await?;
    if !still || !outdated(&mut tx, new.id, &pages).await?.is_empty() {
        return Ok(());
    }
    let (done, total) = progress(&mut tx, new.id).await?;
    if new.model().is_some() && done < total {
        return Ok(());
    }
    sqlx::query("DELETE FROM search_indexes WHERE active")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE search_indexes SET active = 1 WHERE id = ?")
        .bind(new.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(model = ?new.model(), "search uses the new index");
    Ok(())
}

/// Has the pages indexed for another model, or for none. Search goes on with the index it has
/// until the new one is complete.
pub async fn choose(state: &AppState, chosen: Option<(String, Model)>) -> sqlx::Result<()> {
    let same = |index: &Index| {
        let model = index.model().map(|model| (model.provider, model.id));
        model
            == chosen
                .as_ref()
                .map(|(provider, model)| (provider.clone(), model.id.clone()))
    };
    let mut tx = write(state).await?;
    let indexes = indexes(&mut tx).await?;
    if indexes.last().is_some_and(same) {
        return Ok(());
    }
    sqlx::query("DELETE FROM search_indexes WHERE NOT active")
        .execute(&mut *tx)
        .await?;
    // Back to the one that's still in use: that was all.
    if !indexes.first().is_some_and(same) {
        let (provider, model) = chosen.unzip();
        let size = |size: usize| i64::try_from(size).unwrap_or(i64::MAX);
        sqlx::query(
            "INSERT INTO search_indexes (active, provider, model, model_name, dimensions, max_tokens)
             VALUES (0, ?, ?, ?, ?, ?)",
        )
        .bind(provider)
        .bind(model.as_ref().map(|model| &model.id))
        .bind(model.as_ref().map(|model| &model.name))
        .bind(model.as_ref().map(|model| size(model.dimensions)))
        .bind(model.as_ref().map(|model| size(model.max_tokens)))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    state.search.chosen.notify_one();
    Ok(())
}

/// Starts the tasks.
pub fn start(state: &AppState) {
    tokio::spawn(keep_split(state.clone()));
    for active in [true, false] {
        tokio::spawn(keep_embedded(state.clone(), active));
    }
}

async fn keep_split(state: AppState) {
    // From before the first look, so no change is missed in between.
    let mut changes = state.events.subscribe();
    loop {
        if let Err(err) = sync(&state).await {
            tracing::error!(%err, "couldn't index the pages");
            tokio::time::sleep(RETRY_FIRST).await;
            continue;
        }
        state.search.split.iter().for_each(Notify::notify_one);
        tokio::select! {
            // Having missed some is a change too.
            _ = changes.recv() => {}
            () = state.search.chosen.notified() => {}
        }
        // All of what came meanwhile is done in one go.
        while !matches!(
            changes.try_recv(),
            Err(TryRecvError::Empty | TryRecvError::Closed)
        ) {}
    }
}

/// Why an index's passages can't be embedded now, and when to try again.
pub struct Trouble {
    pub why: String,
    until: Instant,
    wait: Duration,
}

/// Works on the active index, or on the one that's to replace it. They're apart, so that a change is
/// soon found also while a new model takes its time with every page, or the old one is gone.
async fn keep_embedded(state: AppState, active: bool) {
    let split = &state.search.split[usize::from(active)];
    loop {
        let index = match async { indexes(&mut *state.db.acquire().await?).await }.await {
            Ok(indexes) => {
                let gone = |id: &i64| indexes.iter().all(|index| index.id != *id);
                state.search.troubles().retain(|id, _| !gone(id));
                indexes.into_iter().find(|index| index.active == active)
            }
            Err(err) => {
                tracing::error!(%err, "couldn't read the search indexes");
                tokio::time::sleep(RETRY_FIRST).await;
                continue;
            }
        };
        let mut retry = None;
        if let Some(index) = index {
            if work_on(&state, &index).await {
                continue;
            }
            retry = state.search.troubles().get(&index.id).map(|trouble| trouble.until);
        }
        let retry = async {
            match retry {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = retry => {}
            () = split.notified() => {}
        }
    }
}

/// Does the next piece of work on an index; false when there's none, or it failed.
async fn work_on(state: &AppState, index: &Index) -> bool {
    let wait = match state.search.troubles().get(&index.id) {
        Some(trouble) if trouble.until > Instant::now() => return false,
        Some(trouble) => (trouble.wait * 2).min(RETRY_LAST),
        None => RETRY_FIRST,
    };
    let result = match index.model() {
        Some(model) => embed_some(state, index, &model).await,
        None => Ok(false),
    };
    let result = match result {
        Ok(false) if !index.active => replace_active(state, index)
            .await
            .map(|()| false)
            .map_err(internal),
        result => result,
    };
    let mut troubles = state.search.troubles();
    match result {
        Ok(worked) => {
            troubles.remove(&index.id);
            worked
        }
        Err(why) => {
            tracing::warn!(why, retry_in = ?wait, "couldn't index passages by meaning");
            let until = Instant::now() + wait;
            troubles.insert(index.id, Trouble { why, until, wait });
            false
        }
    }
}
