//! Serving the built frontend (Vite's `dist/`) so that a deploy shows up on the next load.
//! The same file is in every package's backend; keep them alike.

use std::path::Path;

use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, StatusCode, header::CACHE_CONTROL},
    middleware::{self, Next},
    response::Response,
};
use tower_http::services::ServeDir;

/// Vite's content-hashed files under `/assets/`: a new build gives them new names.
const IMMUTABLE: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
/// Everything else (`index.html`, the favicon, files from `public/`): revalidated on every load,
/// which a 304 keeps cheap.
const NO_CACHE: HeaderValue = HeaderValue::from_static("no-cache");

/// `dir`'s `assets/`, without a fallback, so a missing file (e.g. an old bundle's name after a
/// deploy) is a plain 404 instead of the page.
pub fn assets(dir: &Path) -> ServeDir {
    ServeDir::new(dir.join("assets"))
}

/// Sets `Cache-Control` by path on the responses that don't have one.
pub fn with_cache_control(router: Router) -> Router {
    router.layer(middleware::from_fn(cache_control))
}

async fn cache_control(request: Request, next: Next) -> Response {
    let asset = request.uri().path().starts_with("/assets/");
    let mut response = next.run(request).await;
    let found = response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED;
    // A 404 under /assets/ mustn't be kept: the file may be there after the next deploy.
    let value = if asset && found { IMMUTABLE } else { NO_CACHE };
    response.headers_mut().entry(CACHE_CONTROL).or_insert(value);
    response
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use axum::{
        body::{Body, to_bytes},
        http::{
            HeaderMap,
            header::{CONTENT_TYPE, ETAG, IF_NONE_MATCH},
        },
    };
    use tower::ServiceExt;

    use super::*;
    use crate::frontend as router;

    /// A `dist/` like Vite's, removed when dropped.
    struct Dist(PathBuf);

    impl Dist {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "spa-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(dir.join("assets")).unwrap();
            std::fs::write(dir.join("index.html"), "<html><head></head>page</html>").unwrap();
            std::fs::write(dir.join("favicon.svg"), "<svg/>").unwrap();
            std::fs::write(dir.join("assets/index-abc123.js"), "console.log(1)").unwrap();
            Self(dir)
        }
    }

    impl Drop for Dist {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn get(
        router: &Router,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::get(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        (
            parts.status,
            parts.headers,
            String::from_utf8_lossy(&body).into_owned(),
        )
    }

    fn cache_control(headers: &HeaderMap) -> &str {
        headers[CACHE_CONTROL].to_str().unwrap()
    }

    #[tokio::test]
    async fn the_page_is_revalidated_on_every_load() {
        let dist = Dist::new();
        let router = router(&dist.0);
        for path in ["/", "/index.html", "/some/client/route"] {
            let (status, headers, body) = get(&router, path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert!(body.contains("page"), "{path}");
            assert_eq!(cache_control(&headers), "no-cache", "{path}");
        }
        // The page keeps its <base> for where the system serves the app.
        let (_, _, body) = get(
            &router,
            "/env/x",
            &[("x-forwarded-prefix", "/pkg/computer-use")],
        )
        .await;
        assert!(
            body.contains(r#"<base href="/pkg/computer-use/" />"#),
            "{body}"
        );
        // The page with its <base> is made per request; the file as it is revalidates.
        let (_, headers, _) = get(&router, "/index.html", &[]).await;
        let etag = headers[ETAG].to_str().unwrap().to_owned();
        let (status, headers, _) =
            get(&router, "/index.html", &[(IF_NONE_MATCH.as_str(), &etag)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(cache_control(&headers), "no-cache");
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable() {
        let dist = Dist::new();
        let router = router(&dist.0);
        let (status, headers, body) = get(&router, "/assets/index-abc123.js", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "console.log(1)");
        assert_eq!(
            cache_control(&headers),
            "public, max-age=31536000, immutable"
        );
        let etag = headers[ETAG].to_str().unwrap().to_owned();
        let (status, headers, _) = get(
            &router,
            "/assets/index-abc123.js",
            &[(IF_NONE_MATCH.as_str(), &etag)],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(
            cache_control(&headers),
            "public, max-age=31536000, immutable"
        );
    }

    #[tokio::test]
    async fn a_missing_asset_is_a_404_not_the_page() {
        let dist = Dist::new();
        let router = router(&dist.0);
        for path in ["/assets/nope.js", "/assets/sub/nope.css"] {
            let (status, headers, body) = get(&router, path, &[]).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(!body.contains("page"), "{path}");
            assert!(
                headers.get(CONTENT_TYPE).is_none_or(|t| t != "text/html"),
                "{path}"
            );
            assert_eq!(cache_control(&headers), "no-cache", "{path}");
        }
    }

    #[tokio::test]
    async fn other_files_are_revalidated() {
        let dist = Dist::new();
        let router = router(&dist.0);
        let (status, headers, body) = get(&router, "/favicon.svg", &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "<svg/>");
        assert_eq!(cache_control(&headers), "no-cache");
    }
}
