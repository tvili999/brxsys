//! The models that write the UIs: those of the packages with the model providers' label, called
//! through the system's proxy (see `brxsys-provider-api`). The container gets the system's address
//! and a token in BRXSYS_URL and BRXSYS_TOKEN.

use std::{env, time::Duration};

use brxsys_provider_api::{
    ContentBlock, Effort, Event, LABEL, MESSAGES_PATH, MODELS_PATH, Message, MessagesRequest,
    Model, ModelList, Role, StopReason, Usage, VERSION, sse::Decoder,
};
use futures_util::future::join_all;
use reqwest::{Method, RequestBuilder, Response};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::time::timeout;

use crate::{level::Level, settings::Chosen};

/// What a model that writes UIs is told.
const PROMPT: &str = include_str!("prompt.md");
/// The biggest a UI may be, in bytes. One that gets there won't end well.
const MAX_HTML_BYTES: usize = 60_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the system and a provider get to answer what there is.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a provider may say nothing at all while it answers; the longest a UI may take.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(90);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone)]
pub struct Models {
    /// The system's address without a trailing slash, and the package's token.
    system: Option<(String, String)>,
    http: reqwest::Client,
}

/// Which model writes a UI.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    provider: String,
    model: String,
    effort: Option<Effort>,
}

/// A package that offers models.
pub struct Provider {
    /// The package's name.
    pub id: String,
    /// It's tunnelled in for development.
    pub dev: bool,
    /// Its models, or why they aren't known.
    pub list: Result<ModelList, String>,
}

impl Provider {
    /// Its name for people.
    pub fn name(&self) -> &str {
        self.list.as_ref().map_or(&self.id, |list| &list.name)
    }

    fn models(&self) -> &[Model] {
        self.list.as_ref().map_or(&[], |list| &list.models)
    }
}

/// The model a level uses, of those there are.
pub struct Picked<'a> {
    pub provider: &'a Provider,
    pub model: &'a Model,
    /// `None` is the model's own default.
    pub effort: Option<Effort>,
}

/// What `level` uses: the model the user chose and no other, or else the preferred one, of the first
/// provider that has it. Without that, one that a provider calls small for the fast level and one it
/// doesn't for the capable one, or else any. The error says why there's none.
pub fn pick<'a>(
    level: Level,
    chosen: Option<&Chosen>,
    providers: &'a [Provider],
) -> Result<Picked<'a>, String> {
    if let Some(chosen) = chosen {
        let provider = providers
            .iter()
            .find(|provider| provider.id == chosen.provider)
            .ok_or_else(|| format!("there's no model provider {} now", chosen.provider))?;
        let list = provider.list.as_ref().map_err(Clone::clone)?;
        let model = list
            .models
            .iter()
            .find(|model| model.id == chosen.model)
            .ok_or_else(|| format!("{} doesn't offer it now", list.name))?;
        let effort = chosen.effort.as_deref().and_then(Effort::parse);
        let effort = effort.filter(|effort| model.efforts.contains(effort));
        return Ok(Picked { provider, model, effort });
    }
    let all = || {
        providers
            .iter()
            .flat_map(|provider| provider.models().iter().map(move |model| (provider, model)))
    };
    let (provider, model) = all()
        .find(|(_, model)| model.id == level.preferred().id)
        .or_else(|| all().find(|(_, model)| model.small == (level == Level::Fast)))
        .or_else(|| all().next())
        .ok_or("there's no model provider that can answer now")?;
    let effort = model.efforts.contains(&Effort::Low).then_some(Effort::Low);
    Ok(Picked { provider, model, effort })
}

/// A UI a model wrote, and what it took.
#[derive(Debug)]
pub struct Written {
    pub html: String,
    pub provider: String,
    pub model: String,
    pub effort: Option<&'static str>,
    pub usage: Usage,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    kind: String,
    installed_at: String,
}

impl Models {
    pub fn from_env() -> Self {
        let read = |name| env::var(name).ok().filter(|value| !value.is_empty());
        let system = read("BRXSYS_URL").zip(read("BRXSYS_TOKEN"));
        if system.is_none() {
            tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; no model can write UIs");
        }
        Self::new(system)
    }

    pub fn new(system: Option<(String, String)>) -> Self {
        let http = reqwest::Client::builder().connect_timeout(CONNECT_TIMEOUT);
        Self {
            system: system.map(|(url, token)| (url.trim_end_matches('/').to_owned(), token)),
            http: http.build().expect("failed to build the HTTP client"),
        }
    }

    /// Has the model of `level`, which is `chosen` if the user chose one, answer `messages` with a UI.
    /// `on_text` hears how many bytes there are so far. An error is for the user.
    pub async fn write(
        &self,
        level: Level,
        chosen: Option<&Chosen>,
        messages: Vec<Message>,
        on_text: impl Fn(usize),
    ) -> Result<Written, String> {
        let choice = self.choose(level, chosen).await?;
        let (text, usage) = timeout(TOTAL_TIMEOUT, self.answer(&choice, messages, on_text))
            .await
            .map_err(|_| "the model took too long")??;
        let html = without_fence(&text);
        if !html.contains('<') {
            return Err("the model answered without a UI".into());
        }
        Ok(Written {
            html: html.to_owned(),
            provider: choice.provider,
            model: choice.model,
            effort: choice.effort.map(Effort::as_str),
            usage,
        })
    }

    /// The model `level` uses now, asking only the provider of the one the user chose, if they did.
    async fn choose(&self, level: Level, chosen: Option<&Chosen>) -> Result<Choice, String> {
        let providers = self.providers(chosen.map(|chosen| chosen.provider.as_str())).await?;
        let picked = pick(level, chosen, &providers).map_err(|why| match chosen {
            Some(Chosen { name, .. }) => format!(
                "{name}, the model chosen for {} UIs, can't be used: {why}. Choose another one in the \
                 settings of the UI maker",
                level.as_str()
            ),
            None => why,
        })?;
        Ok(Choice {
            provider: picked.provider.id.clone(),
            model: picked.model.id.clone(),
            effort: picked.effort,
        })
    }

    /// The model providers with their models, or `only` the one of that name. Packages come before dev
    /// tunnels, and those installed first before the others.
    pub async fn providers(&self, only: Option<&str>) -> Result<Vec<Provider>, String> {
        let path = format!("/api/packages?label={LABEL}%3D{VERSION}");
        let mut packages: Vec<Package> = self
            .read(&path)
            .await
            .map_err(|err| format!("the model providers couldn't be listed: {err}"))?;
        packages.retain(|package| only.is_none_or(|only| package.name == only));
        packages.sort_by_key(|package| (package.kind != "package", package.installed_at.clone()));
        let providers = packages.into_iter().map(|Package { name, kind, .. }| async move {
            let list = self.read(&format!("/pkg/{name}{MODELS_PATH}")).await.map_err(|err| {
                tracing::warn!(provider = name, err, "no models");
                format!("the model provider {name} doesn't answer now")
            });
            Provider { id: name, dev: kind != "package", list }
        });
        Ok(join_all(providers).await)
    }

    async fn answer(
        &self,
        choice: &Choice,
        messages: Vec<Message>,
        on_text: impl Fn(usize),
    ) -> Result<(String, Usage), String> {
        let request = MessagesRequest {
            model: choice.model.clone(),
            effort: choice.effort,
            system: Some(PROMPT.into()),
            messages,
            tools: Vec::new(),
            session: None,
            branch_of: None,
        };
        let path = format!("/pkg/{}{MESSAGES_PATH}", choice.provider);
        let sent = self.request(Method::POST, &path)?.json(&request).send();
        let mut response = timeout(SILENCE_TIMEOUT, sent)
            .await
            .map_err(|_| "the model provider didn't answer")?
            .map_err(|err| format!("the model provider couldn't be reached: {err}"))?;
        if !response.status().is_success() {
            return Err(refusal(response).await);
        }

        let mut decoder = Decoder::default();
        let (mut text, mut usage) = (String::new(), Usage::default());
        loop {
            let chunk = timeout(SILENCE_TIMEOUT, response.chunk())
                .await
                .map_err(|_| "the model provider stopped answering")?;
            let Ok(Some(chunk)) = chunk else {
                return Err("the model provider broke off in the middle".into());
            };
            decoder.push(&chunk);
            while let Some(event) = decoder.next_event() {
                match event {
                    Event::Text { text: more } => {
                        text.push_str(&more);
                        if text.len() > MAX_HTML_BYTES {
                            return Err(format!(
                                "it got too big, over {} KB: ask for a simpler one",
                                MAX_HTML_BYTES / 1_000
                            ));
                        }
                        on_text(text.len());
                    }
                    Event::Usage(took) => usage = took,
                    Event::Error { message, .. } => return Err(message),
                    Event::Stop { reason: StopReason::EndTurn } => return Ok((text, usage)),
                    Event::Stop { reason } => {
                        return Err(match reason {
                            StopReason::MaxTokens => "it got too long for the model".into(),
                            StopReason::Refusal => "the model refused to make it".into(),
                            _ => "the model stopped before it was done".into(),
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, String> {
        let (url, token) = self
            .system
            .as_ref()
            .ok_or("the package doesn't know where the system is")?;
        Ok(self.http.request(method, format!("{url}{path}")).bearer_auth(token))
    }

    async fn read<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let request = self.request(Method::GET, path)?.timeout(LIST_TIMEOUT);
        let response = request.send().await.and_then(Response::error_for_status);
        let response = response.map_err(|err| err.to_string())?;
        response.json().await.map_err(|err| err.to_string())
    }
}

pub fn message(role: Role, text: String) -> Message {
    Message {
        role,
        content: vec![ContentBlock::Text { text }],
    }
}

/// Why a provider refused a request, as far as it says.
async fn refusal(response: Response) -> String {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    match body["error"].as_str() {
        Some(error) => error.chars().take(500).collect(),
        None => format!("the model provider answered {status}"),
    }
}

/// The answer without a code fence around it, which models add although they're told not to.
fn without_fence(text: &str) -> &str {
    let text = text.trim();
    let inside = text
        .strip_prefix("```")
        .and_then(|rest| rest.split_once('\n'))
        .map(|(_, rest)| rest.trim_end().trim_end_matches("```"));
    inside.unwrap_or(text).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_ui_out_of_a_code_fence() {
        for text in ["<p>a</p>", " \n<p>a</p>\n", "```html\n<p>a</p>\n```", "```\n<p>a</p>\n``` \n"] {
            assert_eq!(without_fence(text), "<p>a</p>");
        }
    }
}
