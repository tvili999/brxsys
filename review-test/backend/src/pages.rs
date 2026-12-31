//! The package's own pages: the list of the samples, and connecting the pretend account.

use axum::{
    Router,
    http::header::{CACHE_CONTROL, CONTENT_TYPE},
    response::IntoResponse,
    routing::get,
};

pub fn router() -> Router {
    let file = |kind: &'static str, text: &'static str| {
        get(move || async move {
            ([(CONTENT_TYPE, kind), (CACHE_CONTROL, "no-cache")], text).into_response()
        })
    };
    const HTML: &str = "text/html; charset=utf-8";
    Router::new()
        .route("/", file(HTML, include_str!("pages/samples.html")))
        .route("/connect", file(HTML, include_str!("pages/connect.html")))
        .route(
            "/page.css",
            file("text/css", include_str!("pages/page.css")),
        )
        .route(
            "/page.js",
            file("text/javascript", include_str!("pages/page.js")),
        )
}
