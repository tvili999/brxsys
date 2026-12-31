use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    ListedReview, ListedState, REVIEWS_PATH, Reviews, State as ReviewState,
};
use serde::Deserialize;

use crate::{
    api::{Query, Refusal, Shared},
    projects::{self, BOARD},
    samples::{self, ADDRESS},
    user::User,
};

const PER_PAGE: usize = 5;

pub fn router() -> Router<Shared> {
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
    User(user): User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
) -> Result<Json<Reviews>, Refusal> {
    let from: usize = match asked.page.as_deref().map(str::parse) {
        None => 0,
        Some(Ok(from)) if from > 0 && from % PER_PAGE == 0 => from,
        _ => {
            let error = "There’s no such page.";
            return Err(Refusal::new(StatusCode::BAD_REQUEST, error));
        }
    };
    let project = projects::find(&asked.url).await?;
    if project.url != format!("{ADDRESS}{BOARD}") {
        return Ok(Json(Reviews {
            reviews: vec![],
            next: None,
        }));
    }
    let search = asked.search.trim().to_lowercase();
    let changes = memory.changes.lock().unwrap();
    let mut found: Vec<ListedReview> = samples::all()
        .into_iter()
        .map(|mut sample| {
            changes.put_on(&mut sample, user);
            sample.listed()
        })
        .filter(|review| is_in(review.state, asked.state))
        .filter(|review| review.title.to_lowercase().contains(&search))
        .collect();
    found.reverse();
    let next = from.saturating_add(PER_PAGE);
    Ok(Json(Reviews {
        next: (next < found.len()).then(|| next.to_string()),
        reviews: found.into_iter().skip(from).take(PER_PAGE).collect(),
    }))
}

fn is_in(state: ReviewState, listed: ListedState) -> bool {
    match state {
        ReviewState::Open | ReviewState::Draft => listed == ListedState::Open,
        ReviewState::Merged => listed == ListedState::Merged,
        ReviewState::Closed => listed == ListedState::Closed,
    }
}
