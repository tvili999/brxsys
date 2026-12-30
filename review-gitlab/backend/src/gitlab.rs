//! Calling a GitLab server's API with a user's token. Everything goes to the one address that a
//! [`Session`] is for: redirects are followed only under it.

use std::{error::Error as _, time::Duration};

use axum::http::{HeaderMap, Method, StatusCode, header};
use reqwest::{Client, Url, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::time::Instant;

use crate::{address, store::Token};

#[derive(Clone, Copy)]
pub struct Limits {
    /// For one request.
    pub request: Duration,
    /// For everything a page waits for, with what's tried again. The viewer waits a minute.
    pub total: Duration,
    /// Before it's tried again. It doubles each time.
    pub pause: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(15),
            total: Duration::from_secs(45),
            pause: Duration::from_millis(500),
        }
    }
}

const TRIES: u32 = 4;
/// Of one that isn't answered in time, as each of those already takes long.
const SLOW_TRIES: u32 = 2;
/// A renamed project's address leads to the new one.
const MAX_REDIRECTS: usize = 3;
/// Of one answer, and of all the pages of a list together.
const MAX_ANSWER: usize = 64 * 1024 * 1024;
/// The most that GitLab gives.
pub const PER_PAGE: usize = 100;
/// Of a list. GitLab itself keeps no more than a few thousand files of a merge request.
const MAX_PAGES: usize = 100;

/// Why a call didn't work.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// The server doesn't take the token.
    Token(Refused),
    Forbidden,
    /// It isn't there, or the user can't see it.
    NotFound,
    /// Too many calls, with how long to wait, if it says.
    Limited(Option<Duration>),
    Unreachable,
    /// The connection ended before there was an answer.
    Lost,
    /// The server's certificate isn't trusted.
    Certificate,
    Slow,
    /// An error of the server, or of what's in front of it.
    Down(u16),
    /// It leads to another address.
    Elsewhere(String),
    /// The answer isn't GitLab's.
    Nonsense,
    /// More than is read.
    TooLarge,
    Other(u16),
    /// Of a change that may have been made anyway, with why that isn't known.
    Unsure(Box<Failure>),
}

/// What's wrong with a token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    Expired,
    Revoked,
    Unknown,
    /// It can't do enough.
    Scope,
}

impl Failure {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Token(_) | Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Limited(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Slow => StatusCode::GATEWAY_TIMEOUT,
            Self::Unsure(failure) => failure.status(),
            _ => StatusCode::BAD_GATEWAY,
        }
    }

    /// A sentence for people about the server at the address.
    pub fn says(&self, address: &str) -> String {
        let server = address::short(address);
        match self {
            Self::Token(Refused::Expired) => "This token has expired. Create a new one.".into(),
            Self::Token(Refused::Revoked) => "This token was revoked. Create a new one.".into(),
            Self::Token(Refused::Unknown) => {
                format!(
                    "{server} doesn’t know this token. See whether it’s complete, and made there."
                )
            }
            Self::Token(Refused::Scope) => {
                "This token may not do enough. Create one with the api scope.".into()
            }
            Self::Forbidden => format!(
                "{server} doesn’t let your account do this. Its administrators can say why, such as \
                 a rule about where you connect from."
            ),
            Self::NotFound => format!("{server} doesn’t have this, or your account can’t see it."),
            Self::Limited(after) => {
                let when = after.map_or("in a few minutes".into(), wait_of);
                format!("{server} limits how often it can be asked. Try again {when}.")
            }
            Self::Unreachable => format!(
                "{server} can’t be reached from brxsys. See whether it’s running, and whether \
                 brxsys’s machine can reach it."
            ),
            Self::Lost => format!("{server} ended the connection without an answer."),
            Self::Certificate => format!(
                "The certificate of {server} isn’t trusted, so nothing was sent to it. Its \
                 administrators have to fix that."
            ),
            Self::Slow => format!("{server} didn’t answer in time."),
            Self::Down(status) => format!("{server} has a problem of its own (error {status})."),
            Self::Elsewhere(to) => format!(
                "{server} leads on to {to}, where your token isn’t sent. If the server moved, \
                 correct its address in the GitLab package’s settings."
            ),
            Self::Nonsense => format!(
                "{server} answers, but not as GitLab does. See whether its address is right in the \
                 GitLab package’s settings."
            ),
            Self::TooLarge => format!("This is more than can be shown here. Open it at {server}."),
            Self::Other(status) => format!("{server} refused the call (error {status})."),
            Self::Unsure(failure) => failure.says(address),
        }
    }
}

fn wait_of(time: Duration) -> String {
    match time.as_secs().max(1) {
        1 => "in a second".into(),
        seconds @ ..=90 => format!("in {seconds} seconds"),
        seconds => format!("in {} minutes", seconds.div_ceil(60)),
    }
}

pub struct Gitlab {
    http: Client,
    limits: Limits,
}

impl Gitlab {
    pub fn new(limits: Limits) -> Self {
        // reqwest's TLS needs a crypto provider. It's an error when there's one already.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = Client::builder()
            .redirect(Policy::none())
            .connect_timeout(limits.request.min(Duration::from_secs(5)))
            .user_agent("brxsys")
            .build()
            .expect("the HTTP client builds");
        Self { http, limits }
    }

    /// For calls to the server at the address, all of them together within the time limit.
    pub fn session(&self, address: &str, token: Option<Token>) -> Result<Session<'_>, Failure> {
        let api = Url::parse(address).and_then(|url| url.join("api/v4/"));
        Ok(Session {
            gitlab: self,
            api: api.map_err(|_| Failure::Nonsense)?,
            token,
            until: Instant::now() + self.limits.total,
        })
    }

    /// Whether there's a GitLab at the address. It's asked without a token, which it refuses in its
    /// own way.
    pub async fn test(&self, address: &str) -> Result<(), Failure> {
        #[derive(Deserialize)]
        struct Version {
            #[serde(rename = "version")]
            _version: String,
        }
        let session = self.session(address, None)?;
        match session.once(&Call::read(session.url(&["version"]))).await {
            Ok(answer) => read::<Version>(&answer.body).map(|_| ()),
            Err(Failure::Token(_)) => Ok(()),
            // GitLab has this for sure.
            Err(Failure::NotFound) => Err(Failure::Nonsense),
            Err(failure) => Err(failure),
        }
    }
}

pub struct Session<'a> {
    gitlab: &'a Gitlab,
    /// With a slash at its end.
    api: Url,
    token: Option<Token>,
    until: Instant,
}

struct Call {
    method: Method,
    url: Url,
    body: Option<Value>,
}

impl Call {
    fn read(url: Url) -> Self {
        Self {
            method: Method::GET,
            url,
            body: None,
        }
    }
}

struct Answer {
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn next_page(&self, page: usize, is_full: bool) -> Option<usize> {
        let next = match self.headers.get("x-next-page") {
            Some(next) => next.to_str().ok()?.parse().ok(),
            // Something in between left it out.
            None => is_full.then_some(page + 1),
        };
        next.filter(|next| *next > page)
    }
}

pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<usize>,
}

#[derive(Deserialize)]
pub struct User {
    pub id: u64,
    pub username: String,
    pub name: String,
}

/// What a token is, asked with itself.
#[derive(Deserialize)]
pub struct About {
    #[serde(default)]
    pub scopes: Vec<String>,
    pub expires_at: Option<String>,
}

impl Session<'_> {
    pub async fn user(&self) -> Result<User, Failure> {
        self.get(&self.url(&["user"])).await
    }

    /// None when the server is too old to say.
    pub async fn about_token(&self) -> Result<Option<About>, Failure> {
        match self
            .get(&self.url(&["personal_access_tokens", "self"]))
            .await
        {
            Ok(about) => Ok(Some(about)),
            Err(Failure::NotFound) => Ok(None),
            Err(failure) => Err(failure),
        }
    }

    /// Of the API, with each part escaped: also the slashes in a project's path.
    pub fn url(&self, parts: &[&str]) -> Url {
        let mut url = self.api.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(parts);
        }
        url
    }

    pub async fn get<T: DeserializeOwned>(&self, url: &Url) -> Result<T, Failure> {
        read(&self.send(Call::read(url.clone())).await?.body)
    }

    /// Changes something. An answer that isn't what it should be comes after the change was made.
    pub async fn write<T: DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Value,
    ) -> Result<T, Failure> {
        let body = Some(body);
        let answer = self.send(Call { method, url, body }).await?;
        read(&answer.body).map_err(|failure| Failure::Unsure(failure.into()))
    }

    pub async fn delete(&self, url: Url) -> Result<(), Failure> {
        let (method, body) = (Method::DELETE, None);
        self.send(Call { method, url, body }).await.map(|_| ())
    }

    /// A list, with all its pages. One that doesn't end is too large.
    pub async fn list<T: DeserializeOwned>(&self, url: &Url) -> Result<Vec<T>, Failure> {
        let mut items: Vec<T> = Vec::new();
        let mut page = 1;
        let mut size = 0;
        for _ in 0..MAX_PAGES {
            let mut url = url.clone();
            url.query_pairs_mut()
                .append_pair("per_page", &PER_PAGE.to_string())
                .append_pair("page", &page.to_string());
            let answer = self.send(Call::read(url)).await?;
            size += answer.body.len();
            if size > MAX_ANSWER {
                return Err(Failure::TooLarge);
            }
            let mut more: Vec<T> = read(&answer.body)?;
            let next = answer.next_page(page, more.len() == PER_PAGE);
            items.append(&mut more);
            match next {
                Some(next) => page = next,
                None => return Ok(items),
            }
        }
        Err(Failure::TooLarge)
    }

    pub async fn page<T: DeserializeOwned>(
        &self,
        url: &Url,
        page: usize,
        per_page: usize,
    ) -> Result<Page<T>, Failure> {
        let mut url = url.clone();
        url.query_pairs_mut()
            .append_pair("per_page", &per_page.to_string())
            .append_pair("page", &page.to_string());
        let answer = self.send(Call::read(url)).await?;
        let items: Vec<T> = read(&answer.body)?;
        let next = answer.next_page(page, items.len() == per_page);
        Ok(Page { items, next })
    }

    pub async fn count(&self, url: &Url) -> Result<Option<u32>, Failure> {
        let mut url = url.clone();
        url.query_pairs_mut().append_pair("per_page", "1");
        let answer = self.send(Call::read(url)).await?;
        let total = answer.headers.get("x-total");
        Ok(total.and_then(|total| total.to_str().ok()?.parse().ok()))
    }

    /// Tries again what can pass by itself. A change is tried again only when the server surely
    /// didn't make it, so that nothing is done twice.
    async fn send(&self, call: Call) -> Result<Answer, Failure> {
        let mut pause = self.gitlab.limits.pause;
        let mut tries = 0;
        // A change isn't begun when there's hardly time for its answer: it wouldn't be known.
        let needed = match call.method {
            Method::GET => Duration::ZERO,
            _ => self.gitlab.limits.request / 2,
        };
        if Instant::now() + needed > self.until {
            return Err(Failure::Slow);
        }
        loop {
            let failure = match self.once(&call).await {
                Ok(answer) => return Ok(answer),
                Err(failure) => failure,
            };
            tries += 1;
            let (most, wait) = match &failure {
                Failure::Unreachable => (TRIES, pause),
                Failure::Limited(after) => (TRIES, after.unwrap_or_default().max(pause)),
                Failure::Token(_) | Failure::Forbidden | Failure::NotFound => return Err(failure),
                Failure::Certificate | Failure::Elsewhere(_) | Failure::Other(_) => {
                    return Err(failure);
                }
                _ if call.method != Method::GET => return Err(Failure::Unsure(failure.into())),
                Failure::Slow => (SLOW_TRIES, pause),
                Failure::Lost | Failure::Down(_) => (TRIES, pause),
                _ => return Err(failure),
            };
            if tries >= most || Instant::now() + wait + needed >= self.until {
                return Err(failure);
            }
            tracing::debug!(path = call.url.path(), ?failure, ?wait, "trying again");
            tokio::time::sleep(wait).await;
            pause *= 2;
        }
    }

    async fn once(&self, call: &Call) -> Result<Answer, Failure> {
        let left = self.until.saturating_duration_since(Instant::now());
        tokio::time::timeout(left.min(self.gitlab.limits.request), self.follow(call))
            .await
            .unwrap_or(Err(Failure::Slow))
    }

    async fn follow(&self, call: &Call) -> Result<Answer, Failure> {
        let mut url = call.url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = self.gitlab.http.request(call.method.clone(), url.clone());
            if let Some(body) = &call.body {
                request = request.json(body);
            }
            if let Some(token) = &self.token {
                let token = token.header().ok_or(Failure::Token(Refused::Unknown))?;
                request = request.header("PRIVATE-TOKEN", token);
            }
            let mut response = request.send().await.map_err(|err| failure_of(&err))?;
            let status = response.status();
            if status.is_redirection() {
                if call.method != Method::GET {
                    return Err(Failure::Other(status.as_u16()));
                }
                let to = response.headers().get(header::LOCATION);
                let to = to.and_then(|to| url.join(to.to_str().ok()?).ok());
                let to = to.ok_or(Failure::Nonsense)?;
                // The start of a parsed address can't be another server's.
                if !to.as_str().starts_with(self.api.as_str()) {
                    return Err(Failure::Elsewhere(origin(&to)));
                }
                url = to;
                continue;
            }
            let headers = std::mem::take(response.headers_mut());
            let mut body = Vec::new();
            while let Some(part) = response.chunk().await.map_err(|err| failure_of(&err))? {
                body.extend_from_slice(&part);
                if body.len() > MAX_ANSWER {
                    return Err(Failure::TooLarge);
                }
            }
            return match status.is_success() {
                true => Ok(Answer { headers, body }),
                false => Err(refusal(status, &headers, &body)),
            };
        }
        Err(Failure::Nonsense)
    }
}

fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(body).map_err(|_| Failure::Nonsense)
}

fn failure_of(err: &reqwest::Error) -> Failure {
    if err.is_timeout() {
        return Failure::Slow;
    }
    let mut cause = err.source();
    while let Some(err) = cause {
        if err.to_string().contains("certificate") {
            return Failure::Certificate;
        }
        cause = err.source();
    }
    match err.is_connect() {
        true => Failure::Unreachable,
        false => Failure::Lost,
    }
}

/// GitLab's errors are JSON, except the one for too many calls. Others are of something else, such
/// as a login page in front of it. What they say isn't passed on, as it can repeat what was sent.
fn refusal(status: StatusCode, headers: &HeaderMap, body: &[u8]) -> Failure {
    #[derive(Deserialize)]
    struct Said {
        #[serde(default)]
        error: String,
        #[serde(default)]
        error_description: String,
    }
    match status.as_u16() {
        429 => {
            let after = headers.get(header::RETRY_AFTER);
            let after = after.and_then(|after| after.to_str().ok()?.parse().ok());
            return Failure::Limited(after.map(Duration::from_secs));
        }
        status @ 500.. => return Failure::Down(status),
        _ => {}
    }
    let Ok(said) = serde_json::from_slice::<Said>(body) else {
        return Failure::Nonsense;
    };
    match status {
        StatusCode::UNAUTHORIZED if said.error_description.contains("expired") => {
            Failure::Token(Refused::Expired)
        }
        StatusCode::UNAUTHORIZED if said.error_description.contains("revoked") => {
            Failure::Token(Refused::Revoked)
        }
        StatusCode::UNAUTHORIZED => Failure::Token(Refused::Unknown),
        StatusCode::FORBIDDEN if said.error == "insufficient_scope" => {
            Failure::Token(Refused::Scope)
        }
        StatusCode::FORBIDDEN => Failure::Forbidden,
        StatusCode::NOT_FOUND => Failure::NotFound,
        status => Failure::Other(status.as_u16()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_to_wait() {
        let says = |seconds| wait_of(Duration::from_secs(seconds));
        assert_eq!(says(0), "in a second");
        assert_eq!(says(40), "in 40 seconds");
        assert_eq!(says(3001), "in 51 minutes");
    }

    #[test]
    fn what_isnt_json_isnt_gitlabs() {
        let refusal = |status: u16, body: &str| {
            let status = StatusCode::from_u16(status).unwrap();
            refusal(status, &HeaderMap::new(), body.as_bytes())
        };
        assert_eq!(refusal(401, "<html>Sign in</html>"), Failure::Nonsense);
        assert_eq!(refusal(404, "<html>Nothing</html>"), Failure::Nonsense);
        assert_eq!(refusal(502, "<html>Bad gateway</html>"), Failure::Down(502));
        assert_eq!(refusal(429, "Retry later"), Failure::Limited(None));
        let blocked = r#"{"message":{"blocked":true}}"#;
        assert_eq!(refusal(403, blocked), Failure::Forbidden);
    }
}
