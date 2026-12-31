//! Talking to the brxsys system: the container gets its address and a token in BRXSYS_URL and
//! BRXSYS_TOKEN, and its name in BRXSYS_PKG_NAME.

use std::{env, time::Duration};

use serde::Serialize;

#[derive(Serialize)]
struct Page<'a> {
    package: &'a str,
    /// `page` (can be pinned in the shell) or `settings` (a section of the app's settings).
    kind: &'a str,
    /// Settings pages' route in the app's settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    path: &'a str,
    title: &'a str,
}

/// The pages this app shows in the system: kind, name (settings pages only), path and title.
const PAGES: &[(&str, Option<&str>, &str, &str)] =
    &[("settings", Some("secrets"), "/settings", "Secrets")];

/// Registers the app's pages, retrying until the system takes them: it may not be up yet, or the
/// dev tunnel may still be connecting. Registering is idempotent, so this runs on every start.
pub async fn register_pages() {
    let (Some(url), Some(token), Some(package)) = (
        non_empty("BRXSYS_URL"),
        non_empty("BRXSYS_TOKEN"),
        own_package(),
    ) else {
        tracing::warn!(
            "BRXSYS_URL, BRXSYS_TOKEN or BRXSYS_PKG_NAME isn't set; not registering pages"
        );
        return;
    };
    let client = reqwest::Client::new();
    let endpoint = format!("{}/api/pages", url.trim_end_matches('/'));

    for &(kind, name, path, title) in PAGES {
        let mut delay = Duration::from_secs(1);
        loop {
            let result = client
                .put(&endpoint)
                .bearer_auth(&token)
                .json(&Page {
                    package: &package,
                    kind,
                    name,
                    path,
                    title,
                })
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            match result {
                Ok(_) => {
                    tracing::info!(kind, path, title, "registered page");
                    break;
                }
                Err(err) => {
                    tracing::warn!(path, %err, retry_in = ?delay, "couldn't register page");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(30));
                }
            }
        }
    }
}

pub fn own_package() -> Option<String> {
    non_empty("BRXSYS_PKG_NAME")
}

fn non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}
