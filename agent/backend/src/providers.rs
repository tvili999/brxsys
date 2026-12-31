//! Model providers: packages (or dev tunnels) with the `brxsys.ai-provider` label, called through
//! the system's proxy (see `brxsys-provider-api`). A provider that doesn't say what models it has,
//! or has none (e.g. it isn't signed in), isn't offered.

use std::time::Duration;

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{
    Effort, ErrorKind, Event, LABEL, MESSAGES_PATH, MODELS_PATH, MessagesRequest, Model, ModelList,
    VERSION, sse,
};
use futures_util::{Stream, StreamExt, future::join_all};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    router::{Auto, Tier},
    routes::{ROUTES, Route, Routes},
    system_api::{Package, SystemApi},
    user::User,
};

/// How long a provider gets to list its models; a slow one is left out rather than holding up the
/// page.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Providers {
    api: SystemApi,
    /// The model routes and auto models, which are listed as a provider of their own (see
    /// `routes.rs` and `router.rs`).
    routes: Routes,
}

/// What answered a request: the provider and its model, and when the request named a route or an
/// auto model, the route's name and the auto model's tier. Kept with the reply (see
/// `sessions::Message`), for the page to show.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ServedBy {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<Tier>,
}

#[derive(Serialize)]
pub struct Provider {
    /// The package's name: what a session stores, and where it's called.
    pub id: String,
    pub name: String,
    /// A dev tunnel rather than an installed package.
    pub dev: bool,
    pub models: Vec<Model>,
    /// The ids of the models that are auto models (see `router.rs`), for the routes provider.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub auto_models: Vec<String>,
}

impl Providers {
    pub fn new(api: SystemApi, db: sqlx::SqlitePool) -> Self {
        Self {
            api,
            routes: Routes::new(db),
        }
    }

    /// The system they're called through.
    pub fn system_api(&self) -> &SystemApi {
        &self.api
    }

    pub fn routes(&self) -> &Routes {
        &self.routes
    }

    /// The providers that answer with models, by name, and the model routes after them, then the
    /// auto models.
    pub async fn list(&self) -> Vec<Provider> {
        let mut providers = self.list_providers().await;
        let routes = match self.routes.all().await {
            Ok(routes) => routes
                .iter()
                .filter_map(|route| route_model(route, &providers))
                .collect::<Vec<_>>(),
            Err(err) => {
                tracing::warn!(?err, "couldn't read the model routes");
                Vec::new()
            }
        };
        let autos = match self.routes.autos().await {
            Ok(autos) => autos
                .iter()
                .filter_map(|auto| auto_model(auto, &routes))
                .collect::<Vec<_>>(),
            Err(err) => {
                tracing::warn!(?err, "couldn't read the auto models");
                Vec::new()
            }
        };
        let auto_models = autos.iter().map(|auto| auto.id.clone()).collect();
        let models = [routes, autos].concat();
        if !models.is_empty() {
            providers.push(Provider {
                id: ROUTES.into(),
                name: "Routes".into(),
                dev: false,
                models,
                auto_models,
            });
        }
        providers
    }

    async fn list_providers(&self) -> Vec<Provider> {
        let Ok((url, token)) = self.api.system() else {
            return Vec::new();
        };
        let packages = match self.api.packages(LABEL, VERSION).await {
            Ok(packages) => packages,
            Err(err) => {
                tracing::warn!(%err, "couldn't list the providers");
                return Vec::new();
            }
        };

        let answers = join_all(packages.into_iter().map(|package| async move {
            match self.models(url, token, &package.name).await {
                Ok(list) => Some(provider(package, list)),
                Err(err) => {
                    tracing::warn!(provider = package.name, %err, "a provider didn't answer");
                    None
                }
            }
        }))
        .await;

        let mut providers: Vec<_> = answers
            .into_iter()
            .flatten()
            .filter(|provider| !provider.models.is_empty())
            .collect();
        providers.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        providers
    }

    /// What a provider says its models are.
    async fn models(&self, url: &str, token: &str, provider: &str) -> reqwest::Result<ModelList> {
        self.api
            .http
            .get(format!("{url}/pkg/{provider}{MODELS_PATH}"))
            .timeout(LIST_TIMEOUT)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)?
            .json()
            .await
    }

    /// The model as its provider says it is now (how many tokens its context holds, whether it
    /// can see images); `None` when the provider doesn't have it or doesn't answer. An auto model
    /// is what its tiers' models have in common, as any of them may answer.
    pub async fn model(&self, provider: &str, model: &str) -> Option<Model> {
        if provider == ROUTES
            && let Some(auto) = self.routes.find_auto(model).await
        {
            let mut models = Vec::new();
            for tier in Tier::ALL {
                let route = self.routes.tier_route(&auto, tier).await.ok()?;
                models.push(Box::pin(self.model(ROUTES, &route.id.to_string())).await?);
            }
            let models: Vec<&Model> = models.iter().collect();
            return common_model(auto.id.to_string(), auto.name, None, &models);
        }
        if provider == ROUTES {
            let entry = self.routes.active(&self.routes.find(model).await?)?;
            return Box::pin(self.model(&entry.provider, &entry.model)).await;
        }
        let (url, token) = self.api.system().ok()?;
        match self.models(url, token, provider).await {
            Ok(list) => {
                let mut model = list.models.into_iter().find(|m| m.id == model)?;
                model.context_window = model.context_window.filter(|window| *window > 0);
                Some(model)
            }
            Err(err) => {
                tracing::warn!(provider, %err, "a provider didn't say its models");
                None
            }
        }
    }

    /// The model for a quick job on the side of a session: its provider's small model, or else
    /// the session's own. `None` when the provider doesn't answer, or has neither.
    pub async fn quick_model(&self, provider: &str, model: &str) -> Option<Model> {
        let provider = self.list().await.into_iter().find(|p| p.id == provider)?;
        let models = provider.models;
        let small = models.iter().find(|m| m.small);
        small.or_else(|| models.iter().find(|m| m.id == model)).cloned()
    }

    /// Asks a provider for an answer, and says which answers. The stream ends with its `stop` or
    /// `error` event; when the answer breaks off before one, it ends with an error made here.
    ///
    /// A route is answered by its active entry's provider, or refused with why it's stopped. An
    /// auto model is answered by the route of `tier`, or of [`Tier::SIDE`] when that's `None` (a
    /// quick job on the side of a session). A provider's usage limit, said in its answer, is
    /// remembered for the routes (see `routes.rs`); on a route, the error then says what the route
    /// does about it.
    pub async fn answer(
        &self,
        provider: &str,
        request: &MessagesRequest,
        tier: Option<Tier>,
    ) -> Result<(ServedBy, impl Stream<Item = Event> + use<>), String> {
        let (route, served, request) = if provider == ROUTES {
            let (route, tier) = match self.routes.find_auto(&request.model).await {
                Some(auto) => {
                    let tier = tier.unwrap_or(Tier::SIDE);
                    (self.routes.tier_route(&auto, tier).await?, Some(tier))
                }
                None => {
                    let route = self
                        .routes
                        .find(&request.model)
                        .await
                        .ok_or("that model route doesn't exist any more")?;
                    (route, None)
                }
            };
            let entry = self.routes.resolve(&route)?;
            let served = ServedBy {
                provider: entry.provider,
                model: entry.model.clone(),
                route: Some(route.name.clone()),
                tier,
            };
            let request = MessagesRequest {
                model: entry.model,
                ..request.clone()
            };
            (Some(route), served, request)
        } else {
            let served = ServedBy {
                provider: provider.to_owned(),
                model: request.model.clone(),
                route: None,
                tier: None,
            };
            (None, served, request.clone())
        };
        let this = self.clone();
        let source = served.provider.clone();
        let stream = self.answer_by(&source, &request).await?;
        let stream = stream.map(move |event| match event {
            Event::Error {
                kind: Some(ErrorKind::UsageLimit),
                message,
                resets_at,
                retryable,
            } => {
                let new = this.routes.note_limit(&source, &message, resets_at);
                let message = route
                    .as_ref()
                    .and_then(|route| this.routes.resolve(route).err())
                    .unwrap_or(message);
                if new {
                    tokio::spawn(this.clone().notify_limit(source.clone(), message.clone()));
                }
                Event::Error {
                    message,
                    retryable,
                    kind: Some(ErrorKind::UsageLimit),
                    resets_at,
                }
            }
            event => event,
        });
        Ok((served, stream))
    }

    /// Tells the users a provider's usage limit is reached, with a notification (see the system's
    /// `POST /api/notifications`): every run on it stops, and a route waits for them to continue.
    /// The agent doesn't know which user a provider's account is for, so every user it has seen
    /// gets it. A failure is only logged.
    async fn notify_limit(self, provider: String, message: String) {
        let Ok((url, token)) = self.api.system() else {
            return;
        };
        let users: Vec<String> = match sqlx::query_scalar("SELECT username FROM usernames")
            .fetch_all(&self.routes.db)
            .await
        {
            Ok(users) => users,
            Err(err) => {
                tracing::warn!(?err, "couldn't list the users to notify of a usage limit");
                return;
            }
        };
        for user in users {
            let sent = self
                .api
                .http
                .post(format!("{url}/api/notifications"))
                .timeout(LIST_TIMEOUT)
                .bearer_auth(token)
                .json(&serde_json::json!({
                    "user": user,
                    "title": format!("Usage limit reached: {provider}"),
                    "body": message.chars().take(1000).collect::<String>(),
                    "url": format!("/pages/{}/", crate::system::package_name()),
                    "tag": format!("usage-limit-{provider}"),
                }))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            if let Err(err) = sent {
                tracing::warn!(user, %err, "couldn't notify of a usage limit");
            }
        }
    }

    async fn answer_by(
        &self,
        provider: &str,
        request: &MessagesRequest,
    ) -> Result<impl Stream<Item = Event> + use<>, String> {
        let (url, token) = self
            .api
            .system()
            .map_err(|err| format!("{err}, so no provider can be reached"))?;
        let response = self
            .api
            .http
            .post(format!("{url}/pkg/{provider}{MESSAGES_PATH}"))
            .bearer_auth(token)
            .json(request)
            .send()
            .await
            .map_err(|err| format!("couldn't reach {provider}: {err}"))?;
        if !response.status().is_success() {
            let status = response.status();
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            let error = body["error"].as_str().unwrap_or("no details");
            return Err(format!(
                "{provider} refused the request ({status}): {error}"
            ));
        }

        let state = (response.bytes_stream(), sse::Decoder::default(), false);
        Ok(futures_util::stream::unfold(
            state,
            |(mut bytes, mut decoder, done)| async move {
                if done {
                    return None;
                }
                loop {
                    if let Some(event) = decoder.next_event() {
                        let done = event.is_last();
                        return Some((event, (bytes, decoder, done)));
                    }
                    let message = match bytes.next().await {
                        Some(Ok(chunk)) => {
                            decoder.push(&chunk);
                            continue;
                        }
                        Some(Err(err)) => format!("the answer broke off: {err}"),
                        None => "the answer ended early".to_owned(),
                    };
                    let event = Event::error(message, true);
                    return Some((event, (bytes, decoder, true)));
                }
            },
        ))
    }
}

/// A route as a model of the routes provider: its id is the route's, and it offers what all its
/// entries have in common (see [`common_model`]), among the entries whose providers answer now.
/// `None` when none does.
fn route_model(route: &Route, providers: &[Provider]) -> Option<Model> {
    let models: Vec<&Model> = route
        .entries
        .iter()
        .filter_map(|entry| {
            providers
                .iter()
                .find(|provider| provider.id == entry.provider)?
                .models
                .iter()
                .find(|model| model.id == entry.model)
        })
        .collect();
    let entries = route
        .entries
        .iter()
        .map(|entry| format!("{} / {}", entry.provider, entry.model))
        .collect::<Vec<_>>()
        .join(", then ");
    let hint = format!("A route: {entries}.");
    common_model(route.id.to_string(), route.name.clone(), Some(hint), &models)
}

/// An auto model as a model of the routes provider: its id is the auto model's, and it offers
/// what its tiers' routes (`routes`, as models) have in common. `None` unless each tier's route is
/// there.
fn auto_model(auto: &Auto, routes: &[Model]) -> Option<Model> {
    let models = Tier::ALL
        .iter()
        .map(|tier| {
            let id = auto.tiers.get(tier)?.to_string();
            routes.iter().find(|route| route.id == id)
        })
        .collect::<Option<Vec<_>>>()?;
    let tiers = Tier::ALL
        .iter()
        .zip(&models)
        .map(|(tier, route)| format!("{} with {}", tier.name(), route.name))
        .collect::<Vec<_>>()
        .join(", ");
    let hint = format!("An auto model, picking a route per request: {tiers}.");
    common_model(auto.id.to_string(), auto.name.clone(), Some(hint), &models)
}

/// A model made of others, any of which may answer: what they all have in common (the efforts,
/// the smallest window, vision), with the first one's default effort if the others have it too.
/// `None` when there are none.
fn common_model(
    id: String,
    name: String,
    hint: Option<String>,
    models: &[&Model],
) -> Option<Model> {
    let first = models.first()?;
    let efforts: Vec<Effort> = first
        .efforts
        .iter()
        .copied()
        .filter(|effort| models.iter().all(|model| model.efforts.contains(effort)))
        .collect();
    Some(Model {
        id,
        name,
        default_effort: first
            .default_effort
            .filter(|effort| efforts.contains(effort)),
        efforts,
        small: false,
        context_window: models.iter().filter_map(|model| model.context_window).min(),
        hint,
        vision: models.iter().all(|model| model.vision),
    })
}

/// Keeps what the agent can use: models with an id and a name, and effort levels it knows, with a
/// default among them. Only the first model marked small stays marked.
fn provider(package: Package, list: ModelList) -> Provider {
    let mut small = false;
    let models = list
        .models
        .into_iter()
        .filter(|model| !model.id.is_empty() && !model.name.is_empty())
        .map(|mut model| {
            model.efforts.retain(|effort| *effort != Effort::Unknown);
            model.default_effort = model
                .default_effort
                .filter(|effort| model.efforts.contains(effort))
                .or_else(|| model.efforts.first().copied());
            if model.small && std::mem::replace(&mut small, true) {
                model.small = false;
            }
            model.context_window = model.context_window.filter(|window| *window > 0);
            model
        })
        .collect();
    let name = Some(list.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| package.name.clone());
    Provider {
        id: package.name,
        name,
        dev: package.kind == "tunnel",
        models,
        auto_models: Vec::new(),
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/providers", get(list))
}

async fn list(_user: User, State(state): State<AppState>) -> Json<Vec<Provider>> {
    Json(state.providers.list().await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_the_agent_can_use() {
        let model = |id: &str, efforts: Vec<Effort>, default_effort| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts,
            default_effort,
            small: true,
            context_window: None,
            hint: None,
            vision: false,
        };
        let provider = provider(
            Package {
                name: "dev_p".into(),
                kind: "tunnel".into(),
            },
            ModelList {
                name: " ".into(),
                models: vec![
                    model(
                        "a",
                        vec![Effort::Unknown, Effort::Low, Effort::High],
                        Some(Effort::Unknown),
                    ),
                    model("b", vec![], Some(Effort::Max)),
                    model("", vec![], None),
                ],
            },
        );
        assert_eq!(provider.name, "dev_p");
        assert!(provider.dev);
        assert_eq!(provider.models.len(), 2);
        assert_eq!(provider.models[0].efforts, [Effort::Low, Effort::High]);
        assert_eq!(provider.models[0].default_effort, Some(Effort::Low));
        assert_eq!(provider.models[1].default_effort, None);
        let small: Vec<_> = provider.models.iter().map(|m| m.small).collect();
        assert_eq!(small, [true, false]);
    }

    #[test]
    fn passes_hints_through() {
        let model = |id: &str, hint: Option<&str>| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts: vec![],
            default_effort: None,
            small: false,
            context_window: None,
            hint: hint.map(Into::into),
            vision: false,
        };
        let provider = provider(
            Package {
                name: "p".into(),
                kind: "package".into(),
            },
            ModelList {
                name: "P".into(),
                models: vec![model("a", Some("Quick and cheap.")), model("b", None)],
            },
        );
        let written = serde_json::to_value(&provider).unwrap();
        assert_eq!(written["models"][0]["hint"], "Quick and cheap.");
        assert!(written["models"][1].get("hint").is_none(), "{written}");
    }

    /// A provider's usage limit, said in its answer, stops the route that uses it, with the route's
    /// message, and tells the user once, however many runs report it.
    #[tokio::test]
    async fn a_usage_limit_stops_the_route_and_notifies_once() {
        use std::sync::{Arc, Mutex};

        use axum::{
            body::Body,
            routing::{get, post},
        };
        use futures_util::stream;
        use serde_json::{Value, json};

        let notified = Arc::new(Mutex::new(Vec::<Value>::new()));
        let log = Arc::clone(&notified);
        let fake = Router::new()
            .route(
                "/api/packages",
                get(|| async { Json(json!([{ "name": "limited", "kind": "package" }])) }),
            )
            .route(
                "/pkg/limited/ai/v1/models",
                get(|| async {
                    Json(json!({"name": "Limited", "models": [{"id": "m", "name": "M"}]}))
                }),
            )
            .route(
                "/pkg/limited/ai/v1/messages",
                post(|| async {
                    let event = Event::usage_limit("You've hit your limit", Some(4_102_444_800));
                    let body = stream::iter([Ok::<_, std::convert::Infallible>(sse::encode(&event))]);
                    ([("content-type", "text/event-stream")], Body::from_stream(body))
                }),
            )
            .route(
                "/api/notifications",
                post(move |Json(body): Json<Value>| async move {
                    log.lock().unwrap().push(body);
                    Json(json!({"id": 1, "delivered": 1, "failed": 0}))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, fake).await });

        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("state.db")).await.unwrap();
        sqlx::query("INSERT INTO usernames (user_id, username) VALUES (1, 'gabor')")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO routes (id, name, entries) VALUES (7, 'Opus', \
             '[{\"provider\":\"limited\",\"model\":\"m\"},{\"provider\":\"other\",\"model\":\"m\"}]')",
        )
        .execute(&db)
        .await
        .unwrap();
        let providers = Providers::new(SystemApi::at(&url, "token"), db);
        let request = MessagesRequest {
            model: "7".into(),
            effort: None,
            system: None,
            messages: vec![],
            tools: vec![],
            session: None,
            branch_of: None,
        };

        // The first run hits the limit: its error is the route's.
        let (served, events) = providers.answer(ROUTES, &request, None).await.unwrap();
        assert_eq!(served.route.as_deref(), Some("Opus"));
        let events: Vec<_> = events.collect().await;
        let [Event::Error { message, kind, resets_at, .. }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(*kind, Some(ErrorKind::UsageLimit));
        assert_eq!(*resets_at, Some(4_102_444_800));
        assert!(message.contains("Stopped") && message.contains("“Opus”"), "{message}");
        assert!(message.contains("other / m"), "{message}");

        // The next is refused without asking the provider.
        let refused = providers.answer(ROUTES, &request, None).await.err().unwrap();
        assert!(refused.contains("You've hit your limit"), "{refused}");

        // One notification to the user, whichever way it's reported.
        for _ in 0..50 {
            if !notified.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let notified = notified.lock().unwrap();
        assert_eq!(notified.len(), 1, "{notified:?}");
        assert_eq!(notified[0]["user"], "gabor");
        assert_eq!(notified[0]["title"], "Usage limit reached: limited");
        assert!(notified[0]["body"].as_str().unwrap().contains("Stopped"));
    }
}
