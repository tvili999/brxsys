use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{ListedReview, ListedState, REVIEWS_PATH, Review, Reviews};
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Query, Refusal},
    gitlab::Failure,
    projects::{self, OpenedProject},
    reviews::MergeRequest,
    user::User,
};

const LISTED_AT_ONCE: usize = 50;

pub fn router() -> Router<AppState> {
    Router::new().route(REVIEWS_PATH, get(list))
}

#[derive(Deserialize)]
struct Asked {
    url: String,
    state: ListedState,
    #[serde(default)]
    search: String,
    page: Option<String>,
}

async fn list(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Reviews>, Refusal> {
    let page = match asked.page.as_deref().map(str::parse::<u32>) {
        None => 1,
        Some(Ok(page)) if page > 0 => page as usize,
        _ => {
            return Err(Refusal::new(
                StatusCode::BAD_REQUEST,
                "There’s no such page.",
            ));
        }
    };
    let project = projects::open(user, &state, &asked.url).await?;
    let found = project.reviews(asked.state, asked.search.trim(), page);
    found
        .await
        .map(Json)
        .map_err(|failure| project.refusal(&failure))
}

impl OpenedProject<'_> {
    async fn reviews(
        &self,
        state: ListedState,
        search: &str,
        page: usize,
    ) -> Result<Reviews, Failure> {
        let mut url = self
            .session
            .url(&["projects", &self.path, "merge_requests"]);
        let state = match state {
            ListedState::Open => "opened",
            ListedState::Merged => "merged",
            ListedState::Closed => "closed",
        };
        url.query_pairs_mut()
            .append_pair("state", state)
            .append_pair("order_by", "updated_at")
            .append_pair("sort", "desc");
        if !search.is_empty() {
            url.query_pairs_mut().append_pair("search", search);
        }
        let found = self.session.page::<Found>(&url, page, LISTED_AT_ONCE);
        let found = found.await?;
        let reviews = found.items.into_iter().map(|it| self.listed(it));
        Ok(Reviews {
            reviews: reviews.collect::<Result<_, _>>()?,
            next: found.next.map(|next| next.to_string()),
        })
    }

    fn listed(&self, found: Found) -> Result<ListedReview, Failure> {
        let from_fork = found.is_from_fork();
        let at = address::MergeRequest {
            project: self.path.clone(),
            iid: found.merge_request.iid,
        };
        let Review {
            title,
            number,
            state,
            author,
            source_branch,
            target_branch,
            url,
            ..
        } = found.merge_request.review(&at, &self.server.address)?;
        Ok(ListedReview {
            title,
            number,
            state,
            author,
            source_branch,
            target_branch,
            url,
            updated_at: found.updated_at,
            comments: found.user_notes_count,
            from_fork,
        })
    }
}

#[derive(Deserialize)]
struct Found {
    #[serde(flatten)]
    merge_request: MergeRequest,
    updated_at: String,
    user_notes_count: Option<u32>,
    source_project_id: Option<u64>,
    target_project_id: Option<u64>,
}

impl Found {
    fn is_from_fork(&self) -> bool {
        self.source_project_id != self.target_project_id
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn is_from_fork(source: Option<u64>) -> bool {
        let found: Found = serde_json::from_value(json!({
            "iid": 1, "title": "", "state": "opened", "source_branch": "main",
            "target_branch": "main", "web_url": "", "updated_at": "",
            "source_project_id": source, "target_project_id": 7,
        }))
        .unwrap();
        found.is_from_fork()
    }

    #[test]
    fn a_branch_of_another_project_isnt_taken_for_the_projects_own() {
        assert!(!is_from_fork(Some(7)));
        assert!(is_from_fork(Some(8)));
        assert!(is_from_fork(None));
    }
}
