//! Reverse proxy: `/pkg/<name>/...` is forwarded to the package with the `/pkg/<name>` prefix
//! stripped, so the package sees itself at `/`. Bodies are streamed both ways (uploads, SSE), and
//! WebSocket (or any other `Upgrade`) connections are piped through after the handshake.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, Version,
        header::{AUTHORIZATION, CONNECTION, HOST, LOCATION, UPGRADE},
    },
    response::{IntoResponse, Redirect, Response},
};
use hyper::upgrade::OnUpgrade;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioIo},
};

use sqlx::SqlitePool;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{
    AppState,
    auth::{self, AuthUser, Caller},
    error::ApiError,
    tunnels::Tunnel,
    users,
};

pub type HttpClient = Client<HttpConnector, Body>;

const PREFIX: &str = "/pkg/";

/// Headers that describe a single connection, so they must not be forwarded (RFC 9110 7.6.1).
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
];

pub fn client() -> HttpClient {
    let mut connector = HttpConnector::new();
    // A stopped container fails fast (its name stops resolving); this covers one that hangs.
    connector.set_connect_timeout(Some(Duration::from_secs(5)));
    Client::builder(TokioExecutor::new()).build(connector)
}

/// Where a package's requests go: its container, or the dev client of a connected tunnel.
enum Upstream {
    Container(String),
    Tunnel(Arc<Tunnel>),
}

/// Handles everything under `/pkg/`.
pub async fn handle(State(state): State<AppState>, mut req: Request) -> Response {
    let uri = req.uri().clone();
    let path = uri.path().strip_prefix(PREFIX).unwrap_or_default();
    let Some((name, rest)) = path.split_once('/') else {
        // `/pkg/<name>` → `/pkg/<name>/`, or the package's relative URLs would resolve against `/pkg/`.
        let query = uri
            .query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default();
        return Redirect::permanent(&format!("{}/{query}", uri.path())).into_response();
    };
    let upstream = match (state.tunnels.get(name), state.packages.upstream(name)) {
        (Some(tunnel), _) => Upstream::Tunnel(tunnel),
        (None, Some(address)) => Upstream::Container(address),
        (None, None) => return (StatusCode::NOT_FOUND, "No such package.").into_response(),
    };
    let prefix = format!("{PREFIX}{name}");
    // Browsers can't set headers on a WebSocket, so the token may come as `?token=`. It's taken
    // out of the query either way, so it doesn't end up in the package's logs.
    let (query, query_token) = take_query_token(uri.query());
    let path_and_query = format!(
        "/{rest}{}",
        query.map(|query| format!("?{query}")).unwrap_or_default()
    );
    let caller = match auth::bearer_token(req.headers()).or(query_token.as_deref()) {
        // An invalid token is no reason to block: the request goes on as anonymous.
        Some(token) => Caller::from_token(&state, token)
            .await
            .unwrap_or_else(|err| {
                tracing::warn!(%err, "couldn't check a token; forwarding as anonymous");
                None
            }),
        None => None,
    };
    let ForUser {
        caller,
        session,
        made_for_user,
    } = match for_user(&state.db, caller, req.headers_mut()).await {
        Ok(found) => found,
        Err(err) => return err.into_response(),
    };

    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip());
    // HTTP/2 requests carry the host in the URI instead of a header.
    let host = req.headers().get(HOST).cloned().or_else(|| {
        uri.authority()
            .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    });
    let upgrade = upgrade_protocol(req.headers());
    let client_upgrade = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));

    let headers = req.headers_mut();
    remove_hop_by_hop(headers);
    remove_identity_headers(headers);
    if let Some(caller) = &caller {
        set_identity_headers(headers, caller);
    }
    if let Some(session) = session {
        headers.insert("x-brxsys-session", session);
    }
    if made_for_user {
        headers.insert(MADE_FOR_USER, HeaderValue::from_static("1"));
    }
    if let Some(protocol) = &upgrade {
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(UPGRADE, protocol.clone());
    }
    // The package sees the address the browser used, so it can build absolute URLs.
    if let Some(host) = &host {
        headers.insert(HOST, host.clone());
        if !headers.contains_key("x-forwarded-host") {
            headers.insert("x-forwarded-host", host.clone());
        }
    }
    if !headers.contains_key("x-forwarded-proto") {
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http"));
    }
    if let Some(peer) = peer {
        let forwarded_for = match headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            Some(previous) => format!("{previous}, {peer}"),
            None => peer.to_string(),
        };
        if let Ok(value) = HeaderValue::from_str(&forwarded_for) {
            headers.insert("x-forwarded-for", value);
        }
    }
    if let Ok(value) = HeaderValue::from_str(&prefix) {
        headers.insert("x-forwarded-prefix", value);
    }

    let mut res = match &upstream {
        Upstream::Container(address) => {
            let Ok(target) = format!("http://{address}{path_and_query}").parse::<Uri>() else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            *req.uri_mut() = target;
            // The client only speaks HTTP/1 to packages.
            *req.version_mut() = Version::HTTP_11;
            match state.proxy.request(req).await {
                Ok(mut res) => {
                    if res.status() == StatusCode::SWITCHING_PROTOCOLS
                        && let Some(client_upgrade) = client_upgrade
                    {
                        let upstream_upgrade = hyper::upgrade::on(&mut res);
                        pipe(name, client_upgrade, async move {
                            upstream_upgrade.await.map(TokioIo::new)
                        });
                    }
                    res.map(Body::new)
                }
                Err(err) => {
                    tracing::debug!(%err, package = name, "package unreachable");
                    return unreachable();
                }
            }
        }
        Upstream::Tunnel(tunnel) => {
            match tunnel.forward(req, path_and_query, upgrade.is_some()).await {
                Ok((res, upstream_stream)) => {
                    if let (Some(client_upgrade), Some(stream)) = (client_upgrade, upstream_stream)
                    {
                        pipe(name, client_upgrade, async move {
                            Ok::<_, std::convert::Infallible>(stream)
                        });
                    }
                    res
                }
                Err(err) => {
                    tracing::debug!(%err, tunnel = name, "dev tunnel request failed");
                    return unreachable();
                }
            }
        }
    };

    if res.status() != StatusCode::SWITCHING_PROTOCOLS {
        remove_hop_by_hop(res.headers_mut());
    }

    let upstream_address = match &upstream {
        Upstream::Container(address) => Some(address.as_str()),
        Upstream::Tunnel(_) => None,
    };
    if let Some(location) = res.headers().get(LOCATION)
        && let Some(rewritten) =
            rewrite_location(location, &prefix, host.as_ref(), upstream_address)
    {
        res.headers_mut().insert(LOCATION, rewritten);
    }

    res
}

fn unreachable() -> Response {
    (StatusCode::BAD_GATEWAY, "The package isn't responding.").into_response()
}

/// Pipes the browser's upgraded connection to the package's. Both sides switch protocols only
/// once the 101 response is sent, so this waits for them in the background.
fn pipe<S, E>(
    package: &str,
    client_upgrade: OnUpgrade,
    upstream: impl Future<Output = Result<S, E>> + Send + 'static,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let package = package.to_owned();
    tokio::spawn(async move {
        let client = match client_upgrade.await {
            Ok(client) => client,
            Err(err) => return tracing::debug!(%err, package, "upgrade failed"),
        };
        match upstream.await {
            Ok(mut upstream) => {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut upstream).await;
            }
            Err(err) => tracing::debug!(%err, package, "upgrade failed"),
        }
    });
}

/// The protocol of an `Upgrade` request (e.g. `websocket`), if it is one.
fn upgrade_protocol(headers: &HeaderMap) -> Option<HeaderValue> {
    let connection = headers.get(CONNECTION)?.to_str().ok()?;
    connection
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        .then(|| headers.get(UPGRADE).cloned())
        .flatten()
}

fn remove_hop_by_hop(headers: &mut HeaderMap) {
    // `Connection` can name further headers that only apply to this hop.
    let listed: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| HeaderName::try_from(name.trim()).ok())
        .collect();
    for name in listed {
        headers.remove(name);
    }
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
    headers.remove(UPGRADE);
}

/// A package's call can name the user it's made for (an id or a username), e.g. the agent's
/// for the user of the session that makes it. The target then sees that user together with the
/// calling package, as for a user in a package's page.
pub const FOR_USER: &str = "brxsys-for-user";
/// What in the calling package the call comes from, e.g. the agent's session. The target gets it
/// as `X-Brxsys-Session`, to record which session acted.
pub const SESSION: &str = "brxsys-session";
/// Tells the target that a package made the call for the user (see [`FOR_USER`]), rather than
/// the user in a package's page: a package can keep such calls away from what only the user
/// should do in person, e.g. the agent's approvals.
pub const MADE_FOR_USER: &str = "x-brxsys-for-user";

/// The caller as the package sees it, what to pass on as the session, and whether a package
/// named the user.
#[derive(Debug)]
struct ForUser {
    caller: Option<Caller>,
    session: Option<HeaderValue>,
    made_for_user: bool,
}

/// The caller as the package sees it, and the session to pass on: a package's call made for a user
/// (see [`FOR_USER`]) is that user's in the package, marked with [`MADE_FOR_USER`]. Any package may
/// do this for now, as the system has one owner; a real check can come with more users. Until then
/// the targets keep what only the user should do in person (the agent's sessions, the vault's
/// private entries, managing environments, the provider's account) from calls marked so. An unknown
/// user is refused rather than sent on without one. Other callers' requests already carry their
/// user, so they can't name one or a session. Both headers are taken out of the request, and so is
/// the package's token when it names a user: the target knows the caller from the identity headers,
/// and a target that echoes the request mustn't hand the token to that user (e.g. into the agent's
/// chat). The session is passed on only as one positive number; anything else is dropped.
async fn for_user(
    db: &SqlitePool,
    caller: Option<Caller>,
    headers: &mut HeaderMap,
) -> Result<ForUser, ApiError> {
    let named = headers.remove(FOR_USER);
    let session = session_id(headers);
    let Some(Caller::Package(package)) = caller else {
        return Ok(ForUser {
            caller,
            session: None,
            made_for_user: false,
        });
    };
    let Some(named) = named else {
        return Ok(ForUser {
            caller: Some(Caller::Package(package)),
            session,
            made_for_user: false,
        });
    };
    let named = named
        .to_str()
        .map_err(|_| ApiError::BadRequest(format!("{FOR_USER} isn't text")))?
        .trim();
    let user = match named.parse::<i64>() {
        Ok(id) => users::find_by_id(db, id).await?,
        Err(_) => users::find_by_username(db, named).await?,
    };
    let Some(user) = user else {
        return Err(ApiError::BadRequest(format!(
            "{FOR_USER} names no user: {named}"
        )));
    };
    let user = AuthUser {
        id: user.id,
        username: user.username,
    };
    headers.remove(AUTHORIZATION);
    Ok(ForUser {
        caller: Some(Caller::PackageUser { user, package }),
        session,
        made_for_user: true,
    })
}

/// Takes the session header out of the request, and gives it back if it's a single positive
/// number, written plainly.
fn session_id(headers: &mut HeaderMap) -> Option<HeaderValue> {
    let single = headers.get_all(SESSION).iter().count() == 1;
    let value = headers.remove(SESSION)?;
    let id = value.to_str().ok()?;
    let plain = !id.is_empty() && id.len() <= 18 && id.bytes().all(|b| b.is_ascii_digit());
    let positive = id.parse::<i64>().is_ok_and(|id| id > 0);
    (single && plain && positive && !id.starts_with('0')).then_some(value)
}

/// `X-Brxsys-*` headers are reserved for the system to tell packages who is calling; a caller
/// can't set them.
fn remove_identity_headers(headers: &mut HeaderMap) {
    let reserved: Vec<HeaderName> = headers
        .keys()
        .filter(|name| name.as_str().starts_with("x-brxsys-"))
        .cloned()
        .collect();
    for name in reserved {
        headers.remove(name);
    }
}

/// Tells the package who is calling: the user, and the package the call comes from (the package
/// itself for its own page, another one when packages call each other).
fn set_identity_headers(headers: &mut HeaderMap, caller: &Caller) {
    if let Some(user) = caller.user() {
        headers.insert("x-brxsys-user", HeaderValue::from(user.id));
        if let Ok(username) = HeaderValue::from_str(&user.username) {
            headers.insert("x-brxsys-username", username);
        }
    }
    if let Some(package) = caller.package()
        && let Ok(package) = HeaderValue::from_str(package)
    {
        headers.insert("x-brxsys-source-pkg", package);
    }
}

/// Splits the `token` parameter off a query: (the rest of the query, the token).
fn take_query_token(query: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(query) = query else {
        return (None, None);
    };
    let mut token = None;
    let rest: Vec<&str> = query
        .split('&')
        .filter(|pair| match pair.strip_prefix("token=") {
            Some(value) => {
                if token.is_none() && !value.is_empty() {
                    token = Some(value.to_owned());
                }
                false
            }
            None => true,
        })
        .collect();
    let rest = (!rest.is_empty()).then(|| rest.join("&"));
    (rest, token)
}

/// Points a redirect from the package back under its prefix. Handles root-relative paths and
/// absolute URLs to the package itself (by the browser's host or, for a container, its address on
/// the network).
/// Locations that already carry the prefix (the package used `X-Forwarded-Prefix`) and ones to
/// other sites are left alone.
fn rewrite_location(
    location: &HeaderValue,
    prefix: &str,
    host: Option<&HeaderValue>,
    upstream: Option<&str>,
) -> Option<HeaderValue> {
    let location = location.to_str().ok()?;
    let path = if location.starts_with('/') && !location.starts_with("//") {
        location
    } else {
        let rest = location
            .strip_prefix("http://")
            .or_else(|| location.strip_prefix("https://"))?;
        let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let own_host = host.and_then(|host| host.to_str().ok()) == Some(authority);
        if !own_host && Some(authority) != upstream {
            return None;
        }
        path
    };
    if path == prefix || path.starts_with(&format!("{prefix}/")) {
        return (path != location).then(|| HeaderValue::from_str(path).ok())?;
    }
    let separator = if path.starts_with('/') { "" } else { "/" };
    HeaderValue::from_str(&format!("{prefix}{separator}{path}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_token_out_of_the_query() {
        let take = |query| take_query_token(Some(query));
        assert_eq!(take("token=abc"), (None, Some("abc".into())));
        assert_eq!(
            take("a=1&token=abc&b=2"),
            (Some("a=1&b=2".into()), Some("abc".into()))
        );
        assert_eq!(take("a=1&tokens=x"), (Some("a=1&tokens=x".into()), None));
        assert_eq!(take("token="), (None, None));
        assert_eq!(take_query_token(None), (None, None));
    }

    #[tokio::test]
    async fn a_package_calls_for_a_user() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::connect(&dir.path().join("system.db"))
            .await
            .unwrap();
        crate::db::migrate(&db).await.unwrap();
        users::upsert(&db, "admin", "hash").await.unwrap();
        let admin = users::find_by_username(&db, "admin")
            .await
            .unwrap()
            .unwrap();
        let package = || Some(Caller::Package("agent".into()));
        let request = |user: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer bxp_x"));
            headers.insert(FOR_USER, HeaderValue::from_str(user).unwrap());
            headers.insert(SESSION, HeaderValue::from_static("123"));
            headers
        };

        // By id or by name, the package gets the user, the package and the session, but not the
        // calling package's token.
        for named in [admin.id.to_string(), "admin".into()] {
            let mut headers = request(&named);
            let found = for_user(&db, package(), &mut headers).await.unwrap();
            assert!(headers.is_empty(), "the request keeps {headers:?}");
            let mut forwarded = HeaderMap::new();
            set_identity_headers(&mut forwarded, &found.caller.unwrap());
            assert_eq!(forwarded["x-brxsys-user"], admin.id.to_string());
            assert_eq!(forwarded["x-brxsys-username"], "admin");
            assert_eq!(forwarded["x-brxsys-source-pkg"], "agent");
            assert_eq!(found.session.unwrap(), "123");
            assert!(found.made_for_user);
        }

        // A user that doesn't exist is refused, not sent on as the package.
        let unknown = for_user(&db, package(), &mut request("nobody")).await;
        assert!(matches!(unknown, Err(ApiError::BadRequest(_))));

        // Without a user named, the package acts as itself.
        let mut headers = HeaderMap::new();
        headers.insert(SESSION, HeaderValue::from_static("7"));
        let found = for_user(&db, package(), &mut headers).await.unwrap();
        assert!(matches!(found.caller, Some(Caller::Package(name)) if name == "agent"));
        assert_eq!(found.session.unwrap(), "7");
        assert!(!found.made_for_user);

        // Only packages can name a user: a user's call stays theirs, and so does an anonymous one.
        let alice = Caller::User(AuthUser {
            id: 99,
            username: "alice".into(),
        });
        let mut headers = request("admin");
        let found = for_user(&db, Some(alice), &mut headers).await.unwrap();
        assert!(matches!(found.caller, Some(Caller::User(user)) if user.username == "alice"));
        assert!(found.session.is_none() && !found.made_for_user);
        assert_eq!(headers.keys().collect::<Vec<_>>(), [AUTHORIZATION]);
        let found = for_user(&db, None, &mut request("admin")).await.unwrap();
        assert!(found.caller.is_none() && found.session.is_none() && !found.made_for_user);
    }

    #[test]
    fn passes_on_only_a_plain_session_id() {
        let session = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(SESSION, HeaderValue::from_str(value).unwrap());
            }
            let id = session_id(&mut headers);
            assert!(headers.is_empty());
            id.map(|id| id.to_str().unwrap().to_owned())
        };
        assert_eq!(session(&["123"]).as_deref(), Some("123"));
        for bad in [
            &[][..],
            &[""],
            &["0"],
            &["-5"],
            &["+5"],
            &["007"],
            &["abc"],
            &["x y z"],
            &["1, 2"],
            &["1", "2"],
            &[" 12"],
            &["99999999999999999999"],
        ] {
            assert_eq!(session(bad), None, "{bad:?} went through");
        }
    }

    fn rewrite(location: &str) -> Option<String> {
        let host = HeaderValue::from_static("localhost:8080");
        rewrite_location(
            &HeaderValue::from_str(location).unwrap(),
            "/pkg/app",
            Some(&host),
            Some("brxsys-pkg-app:80"),
        )
        .map(|value| value.to_str().unwrap().to_owned())
    }

    #[test]
    fn prefixes_root_relative_paths() {
        assert_eq!(
            rewrite("/login?next=/").as_deref(),
            Some("/pkg/app/login?next=/")
        );
        assert_eq!(rewrite("/").as_deref(), Some("/pkg/app/"));
    }

    #[test]
    fn rewrites_absolute_urls_to_the_package() {
        assert_eq!(
            rewrite("http://localhost:8080/login").as_deref(),
            Some("/pkg/app/login")
        );
        assert_eq!(
            rewrite("http://brxsys-pkg-app:80/a?b").as_deref(),
            Some("/pkg/app/a?b")
        );
        assert_eq!(
            rewrite("http://brxsys-pkg-app:80").as_deref(),
            Some("/pkg/app/")
        );
        assert_eq!(
            rewrite("https://localhost:8080/pkg/app/x").as_deref(),
            Some("/pkg/app/x")
        );
    }

    #[test]
    fn leaves_other_locations_alone() {
        assert_eq!(rewrite("/pkg/app/login"), None);
        assert_eq!(rewrite("/pkg/app"), None);
        assert_eq!(rewrite("relative/path"), None);
        assert_eq!(rewrite("//cdn.example.com/x"), None);
        assert_eq!(rewrite("https://example.com/login"), None);
    }
}
