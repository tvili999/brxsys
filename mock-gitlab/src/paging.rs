//! Lists in pages, with GitLab's headers.

use axum::{
    Json,
    extract::{FromRequestParts, OriginalUri, Query},
    http::{HeaderMap, HeaderValue, request::Parts},
    response::{IntoResponse, Response},
};
use serde_json::Value;

use crate::{Shared, error::ApiError};

const PER_PAGE: usize = 20;
const MAX_PER_PAGE: usize = 100;

pub struct Paging {
    page: usize,
    per_page: usize,
    /// The address of the list, without its parameters.
    url: String,
    /// The other parameters, for the links.
    query: Vec<(String, String)>,
}

impl FromRequestParts<Shared> for Paging {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, mock: &Shared) -> Result<Self, ApiError> {
        let OriginalUri(uri) = OriginalUri::from_request_parts(parts, mock)
            .await
            .unwrap_or_else(|never| match never {});
        let Query(mut query) = Query::<Vec<(String, String)>>::try_from_uri(&uri)
            .map_err(|_| ApiError::invalid("page is invalid"))?;
        let mut number = |name: &str, default| {
            let sent = query.iter().rfind(|(key, _)| key == name);
            let number = match sent.map(|(_, value)| value.as_str()) {
                None | Some("") => Ok(default),
                Some(value) => value
                    .parse::<usize>()
                    .map_err(|_| ApiError::invalid(&format!("{name} is invalid"))),
            };
            query.retain(|(key, _)| key != name);
            number
        };
        let page = number("page", 1)?.max(1);
        let per_page = number("per_page", PER_PAGE)?;
        if per_page == 0 {
            return Err(ApiError::invalid("per_page has a value not allowed"));
        }
        // GitLab's links don't repeat the token.
        query.retain(|(key, _)| key != "private_token");
        let origin = mock.url.base.strip_suffix(&mock.url.path);
        Ok(Self {
            page,
            per_page: per_page.min(MAX_PER_PAGE),
            url: format!("{}{}", origin.unwrap_or(&mock.url.base), uri.path()),
            query,
        })
    }
}

impl Paging {
    /// Answers with the asked page of `all`.
    pub fn answer<T>(&self, all: &[T], json: impl Fn(&T) -> Value) -> Response {
        let pages = all.len().div_ceil(self.per_page).max(1);
        let next = (self.page < pages).then(|| self.page + 1);
        let headers = self.headers(next, Some((all.len(), pages)));
        (headers, Json(self.items(all, json))).into_response()
    }

    pub fn answer_without_total<T>(&self, all: &[T], json: impl Fn(&T) -> Value) -> Response {
        let items = self.items(all, json);
        let full = items.len() == self.per_page;
        let next = full.then(|| self.page + 1);
        (self.headers(next, None), Json(items)).into_response()
    }

    fn items<T>(&self, all: &[T], json: impl Fn(&T) -> Value) -> Vec<Value> {
        let from = (self.page - 1).saturating_mul(self.per_page);
        let items = all.iter().skip(from).take(self.per_page);
        items.map(json).collect()
    }

    fn headers(&self, next: Option<usize>, total: Option<(usize, usize)>) -> HeaderMap {
        let prev = (self.page > 1).then(|| self.page - 1);
        let or_empty = |page: Option<usize>| page.map_or(String::new(), |page| page.to_string());
        let links: Vec<String> = [
            ("prev", prev),
            ("next", next),
            ("first", Some(1)),
            ("last", total.map(|(_, pages)| pages)),
        ]
        .into_iter()
        .filter_map(|(rel, page)| Some(format!("<{}>; rel=\"{rel}\"", self.link(page?))))
        .collect();
        [
            ("link", links.join(", ")),
            ("x-page", self.page.to_string()),
            ("x-per-page", self.per_page.to_string()),
            ("x-prev-page", or_empty(prev)),
            ("x-next-page", or_empty(next)),
        ]
        .into_iter()
        .chain(total.into_iter().flat_map(|(items, pages)| {
            [
                ("x-total", items.to_string()),
                ("x-total-pages", pages.to_string()),
            ]
        }))
        .filter_map(|(name, value)| {
            let name = axum::http::HeaderName::from_static(name);
            Some((name, HeaderValue::from_str(&value).ok()?))
        })
        .collect()
    }

    fn link(&self, page: usize) -> String {
        let mut query = self.query.clone();
        query.push(("page".into(), page.to_string()));
        query.push(("per_page".into(), self.per_page.to_string()));
        let query = serde_urlencoded::to_string(query).unwrap_or_default();
        format!("{}?{query}", self.url)
    }
}
