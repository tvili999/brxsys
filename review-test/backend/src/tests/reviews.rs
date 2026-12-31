use axum::http::StatusCode;
use brxsys_review_provider_api::{Error, Reviews, State};

use super::Client;

fn list(project: &str, rest: &str) -> String {
    format!("/review/v1/reviews?url=https://git.example.com/{project}&{rest}")
}

#[tokio::test]
async fn lists_the_reviews_of_a_project_in_pages() {
    let client = Client::new();
    let board = |rest: &str| list("example/board", rest);
    let (status, first) = client.get::<Reviews>(&board("state=open")).await;
    assert_eq!((status, first.reviews.len()), (StatusCode::OK, 5));
    let next = format!("state=open&page={}", first.next.unwrap());
    let (_, last) = client.get::<Reviews>(&board(&next)).await;
    assert_eq!(last.next, None);
    let mut all = [first.reviews, last.reviews].concat();
    assert_eq!(all.len(), 7);
    assert!(all.iter().any(|review| review.state == State::Draft));
    assert!(all.is_sorted_by(|a, b| a.updated_at > b.updated_at));
    all.retain(|review| review.title.contains("friends"));
    let (_, found) = client
        .get::<Reviews>(&board("state=open&search=FRIENDS"))
        .await;
    assert_eq!(found.reviews, all);
    for (state, number) in [("merged", "!43"), ("closed", "!45")] {
        let path = board(&format!("state={state}"));
        let (_, found) = client.get::<Reviews>(&path).await;
        assert_eq!(found.reviews[0].number, number);
        assert_eq!(found.reviews.len(), 1);
    }
}

#[tokio::test]
async fn the_other_projects_have_none() {
    let client = Client::new();
    let (_, none) = client.get::<Reviews>(&list("friends", "state=open")).await;
    assert_eq!((none.reviews, none.next), (vec![], None));
    let gone = list("example/gone", "state=open");
    assert_eq!(client.get::<Error>(&gone).await.0, StatusCode::NOT_FOUND);
    let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")];
    let path = list("example/board", "state=open");
    let (status, _) = client.send("GET", &path, &for_user).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn says_what_is_wrong_in_the_form_of_the_contract() {
    let client = Client::new();
    for wrong in [
        "",
        "state=lost",
        "state=OPEN",
        "state=open&state=open",
        "state=open&page=x",
        "state=open&page=0",
        "state=open&page=1",
    ] {
        let (status, error) = client.get::<Error>(&list("example/board", wrong)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
        assert!(!error.error.is_empty(), "{wrong}");
    }
}
