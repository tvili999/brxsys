use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    Files, HISTORY_PATH, History, PROJECT_COMMIT_FILES_PATH, PROJECT_COMMIT_PATH, ProjectCommit,
    REFS_PATH, Ref, Refs,
};
use serde::Deserialize;

use crate::{
    AppState,
    commits::{Listed, Repository, is_whole_id},
    error::{Path, Query, Refusal},
    gitlab::{Failure, PER_PAGE},
    projects::{self, OpenedProject},
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(REFS_PATH, get(refs))
        .route(HISTORY_PATH, get(history))
        .route(PROJECT_COMMIT_PATH, get(commit))
        .route(PROJECT_COMMIT_FILES_PATH, get(commit_files))
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn refs(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Refs>, Refusal> {
    let project = projects::open(user, &state, &asked.url).await?;
    let found = project.refs().await;
    found.map(Json).map_err(|failure| project.refusal(&failure))
}

#[derive(Deserialize)]
struct AskedPage {
    url: String,
    from: Option<String>,
    page: Option<String>,
}

async fn history(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<AskedPage>,
) -> Result<Json<History>, Refusal> {
    let from = match asked.from {
        Some(id) if !is_whole_id(&id) => {
            return Err(Refusal::new(StatusCode::BAD_REQUEST, "That’s no commit."));
        }
        from => from,
    };
    let place = match asked.page.as_deref().map(Place::read) {
        None => Place::START,
        Some(Some(place)) => place,
        Some(None) => {
            return Err(Refusal::new(
                StatusCode::BAD_REQUEST,
                "There’s no such page.",
            ));
        }
    };
    let project = projects::open(user, &state, &asked.url).await?;
    match project.history(from.as_deref(), &place).await {
        Ok(Some(history)) => Ok(Json(history)),
        Ok(None) => Err(Refusal::outdated("There are other commits by now.")),
        Err(failure) => Err(project.refusal(&failure)),
    }
}

async fn commit(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<ProjectCommit>, Refusal> {
    let project = projects::open(user, &state, &asked.url).await?;
    let repository = project.repository();
    let found = repository.commit(&id).await;
    found
        .map(|found| Json(project.described(found)))
        .map_err(|failure| repository.refusal(&id, &failure))
}

async fn commit_files(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    let project = projects::open(user, &state, &asked.url).await?;
    let repository = project.repository();
    let found = repository.files(&id).await;
    found
        .map(Json)
        .map_err(|failure| repository.refusal(&id, &failure))
}

#[derive(Debug, PartialEq)]
struct Place {
    page: usize,
    after: Option<String>,
}

impl Place {
    const START: Self = Self {
        page: 1,
        after: None,
    };

    fn read(text: &str) -> Option<Self> {
        let (page, after) = match text.split_once('-') {
            Some((page, after)) => (page, Some(after)),
            None => (text, None),
        };
        let page: u32 = page.parse().ok()?;
        let is_known = page > 1 && after.is_none_or(is_whole_id);
        is_known.then(|| Self {
            page: page as usize,
            after: after.map(str::to_owned),
        })
    }

    fn write(&self) -> String {
        match &self.after {
            Some(after) => format!("{}-{after}", self.page),
            None => self.page.to_string(),
        }
    }
}

impl OpenedProject<'_> {
    fn repository(&self) -> Repository<'_> {
        Repository {
            server: &self.server,
            session: &self.session,
            project: &self.path,
        }
    }

    fn described(&self, listed: Listed) -> ProjectCommit {
        let parents = listed.parent_ids.clone();
        let commit = listed.commit();
        let url = format!(
            "{}{}/-/commit/{}",
            self.server.address, self.path, commit.id
        );
        ProjectCommit {
            commit,
            parents,
            url,
        }
    }

    async fn refs(&self) -> Result<Refs, Failure> {
        let repository = self.repository();
        let branches: Vec<Named> = self.session.list(&repository.url(&["branches"])).await?;
        let tags: Vec<Named> = self.session.list(&repository.url(&["tags"])).await?;
        let default = branches.iter().find(|branch| branch.default);
        Ok(Refs {
            default_branch: default.map(|branch| branch.name.clone()),
            branches: branches.into_iter().filter_map(Named::at).collect(),
            tags: tags.into_iter().filter_map(Named::at).collect(),
        })
    }

    async fn history(&self, from: Option<&str>, place: &Place) -> Result<Option<History>, Failure> {
        let mut url = self.repository().url(&["commits"]);
        url.query_pairs_mut().append_pair("order", "topo");
        match from {
            Some(id) => url.query_pairs_mut().append_pair("ref_name", id),
            None => url.query_pairs_mut().append_pair("all", "true"),
        };
        let found = self
            .session
            .page::<Listed>(&url, place.page, PER_PAGE)
            .await?;
        if let Some(after) = &place.after {
            let last_before = (place.page - 1) * PER_PAGE;
            let still = self.session.page::<Id>(&url, last_before, 1).await?;
            if still.items.first().is_none_or(|it| it.id != *after) {
                return Ok(None);
            }
        }
        let next = found.next.zip(found.items.last()).map(|(page, last)| {
            let after = from.is_none().then(|| last.id.clone());
            Place { page, after }.write()
        });
        let commits = found.items.into_iter().map(|it| self.described(it));
        Ok(Some(History {
            commits: commits.collect(),
            next,
        }))
    }
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    commit: Option<Id>,
    #[serde(default)]
    default: bool,
}

impl Named {
    fn at(self) -> Option<Ref> {
        let commit = self.commit?.id;
        Some(Ref {
            name: self.name,
            commit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_leads_back_to_where_it_was_written() {
        let id = "0123456789".repeat(4);
        for place in [
            Place {
                page: 2,
                after: None,
            },
            Place {
                page: 13,
                after: Some(id),
            },
        ] {
            assert_eq!(Place::read(&place.write()), Some(place));
        }
        for wrong in ["", "0", "1", "x", "-1", "2-", "2-main", "99999999999"] {
            assert_eq!(Place::read(wrong), None, "{wrong}");
        }
    }
}
