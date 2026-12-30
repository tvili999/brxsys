pub mod api_tokens;
mod jwt;
pub mod oidc;
mod opaque;
pub mod package_tokens;
mod password;
mod password_login;

use std::fmt;

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, header::AUTHORIZATION, request::Parts},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

pub use jwt::Jwt;
pub use password_login::PasswordLogin;

use crate::{AppState, error::ApiError, settings, users};

/// Signing key is generated on first start and kept in the DB, so tokens survive restarts.
/// Deleting the `jwt_secret` setting logs everyone out.
pub async fn load_jwt(db: &SqlitePool) -> Result<Jwt, sqlx::Error> {
    let secret = settings::get_or_init(db, "jwt_secret", jwt::generate_secret).await?;
    Ok(Jwt::new(&secret))
}

/// Ensures the admin user exists with the configured password.
pub async fn seed_admin(db: &SqlitePool, username: &str, password: &str) -> Result<(), String> {
    let hash = password::hash(password.to_owned()).await?;
    users::upsert(db, username, &hash)
        .await
        .map_err(|err| err.to_string())
}

pub fn router(oidc: oidc::Oidc) -> Router<AppState> {
    Router::new()
        .merge(login_router().with_state(oidc))
        .route("/me", get(me))
        .route("/package-token", post(package_token))
}

fn login_router() -> Router<oidc::Oidc> {
    oidc::router().route("/login", post(login))
}

/// Who makes a request, from its `Authorization: Bearer <token>` header: a user (user JWT or
/// personal API token), a package (package token), or a user inside a package (package-scoped
/// JWT, e.g. a package page in the shell). Add it as a handler argument to require
/// authentication. Every caller is allowed the same; the identity says who did what.
#[derive(Debug, Clone)]
pub enum Caller {
    User(AuthUser),
    Package(String),
    PackageUser { user: AuthUser, package: String },
}

impl Caller {
    /// The user's name, or the package's when there's no user.
    pub fn name(&self) -> &str {
        match self {
            Self::User(user) | Self::PackageUser { user, .. } => &user.username,
            Self::Package(package) => package,
        }
    }

    pub fn user(&self) -> Option<&AuthUser> {
        match self {
            Self::User(user) | Self::PackageUser { user, .. } => Some(user),
            Self::Package(_) => None,
        }
    }

    pub fn package(&self) -> Option<&str> {
        match self {
            Self::Package(package) | Self::PackageUser { package, .. } => Some(package),
            Self::User(_) => None,
        }
    }

    /// Resolves a bearer token. `None` when it isn't valid (unknown, revoked, expired).
    pub async fn from_token(
        state: &impl AuthState,
        token: &str,
    ) -> Result<Option<Self>, sqlx::Error> {
        // The prefix says which kind of token it is; anything else must be a JWT.
        if token.starts_with(package_tokens::PREFIX) {
            return Ok(package_tokens::authenticate(state.db(), token)
                .await?
                .map(Self::Package));
        }
        if token.starts_with(api_tokens::PREFIX) {
            return Ok(api_tokens::authenticate(state.db(), token)
                .await?
                .map(Self::User));
        }
        let Some(claims) = state.jwt().verify(token) else {
            return Ok(None);
        };
        let Ok(id) = claims.sub.parse() else {
            return Ok(None);
        };
        let user = AuthUser {
            id,
            username: claims.username,
        };
        Ok(Some(match claims.pkg {
            Some(package) => Self::PackageUser { user, package },
            None => Self::User(user),
        }))
    }
}

/// `user admin`, `package hello_world` or `user admin in package hello_world`, for logs.
impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(user) => write!(f, "user {}", user.username),
            Self::Package(package) => write!(f, "package {package}"),
            Self::PackageUser { user, package } => {
                write!(f, "user {} in package {package}", user.username)
            }
        }
    }
}

/// The token in an `Authorization: Bearer <token>` header.
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
}

/// What resolving a token needs. Any router state that has it can take a [`Caller`] or an
/// [`AuthUser`] as a handler argument, not only [`AppState`].
pub trait AuthState: Send + Sync {
    fn db(&self) -> &SqlitePool;
    fn jwt(&self) -> &Jwt;
}

impl AuthState for AppState {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

impl<S: AuthState> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let token = bearer_token(&parts.headers).ok_or(ApiError::Unauthorized)?;
        Self::from_token(state, token)
            .await?
            .ok_or(ApiError::Unauthorized)
    }
}

/// A [`Caller`] with a user, for what belongs to a user account, like its personal API tokens: the
/// user itself, or the user inside a package (a package page has the same access as the shell).
/// Packages on their own are refused, as they have no user.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
}

impl<S: AuthState> FromRequestParts<S> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match Caller::from_request_parts(parts, state).await? {
            Caller::User(user) | Caller::PackageUser { user, .. } => Ok(user),
            Caller::Package(_) => Err(ApiError::Forbidden(
                "this is for users; a package token has none".into(),
            )),
        }
    }
}

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct LoginResponse {
    token: String,
    user: users::User,
}

impl LoginResponse {
    fn new(jwt: &Jwt, user: users::User) -> Result<Self, ApiError> {
        let token = jwt.issue(&user).map_err(ApiError::internal)?;
        Ok(Self { token, user })
    }
}

async fn login(
    State(oidc): State<oidc::Oidc>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    if oidc.is_password_login_off().await? {
        return Err(ApiError::Forbidden(
            "password login is turned off on this system; log in with the identity provider".into(),
        ));
    }
    let user = users::find_by_username(oidc.db(), &req.username).await?;
    let hash = user.as_ref().map(|user| user.password_hash.clone());
    let valid = password::verify(req.password, hash).await;
    let user = user.filter(|_| valid).ok_or(ApiError::InvalidCredentials)?;

    LoginResponse::new(oidc.jwt(), user).map(Json)
}

/// Re-reads the user, so a token for a deleted user stops working here.
async fn me(State(state): State<AppState>, auth: AuthUser) -> Result<Json<users::User>, ApiError> {
    users::find_by_id(&state.db, auth.id)
        .await?
        .map(Json)
        .ok_or(ApiError::Unauthorized)
}

fn is_api_token(headers: &HeaderMap) -> bool {
    bearer_token(headers).is_some_and(|token| token.starts_with(api_tokens::PREFIX))
}

pub struct ShellUser(pub AuthUser);

impl ShellUser {
    async fn authenticate(headers: &HeaderMap, state: &impl AuthState) -> Result<Self, ApiError> {
        let token = bearer_token(headers).ok_or(ApiError::Unauthorized)?;
        match Caller::from_token(state, token).await? {
            None => Err(ApiError::Unauthorized),
            Some(Caller::User(user)) if !is_api_token(headers) => Ok(Self(user)),
            Some(_) => Err(ApiError::Forbidden(
                "only a person signed in to the shell can do this".into(),
            )),
        }
    }
}

impl<S: AuthState> FromRequestParts<S> for ShellUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Self::authenticate(&parts.headers, state).await
    }
}

/// A signed-in user, in the shell or in a package's page, who can open packages' pages. A personal
/// API token is refused: with a page's token it would pass for the user in person, and packages
/// give their own page what they give no token (e.g. the vault a one-time code's setup key).
struct PageUser {
    user: AuthUser,
    caller: Caller,
}

impl<S: AuthState> FromRequestParts<S> for PageUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let caller = Caller::from_request_parts(parts, state).await?;
        if is_api_token(&parts.headers) {
            return Err(ApiError::Forbidden(
                "an API token can't open a package's page; call the package with it instead".into(),
            ));
        }
        let Some(user) = caller.user().cloned() else {
            return Err(ApiError::Forbidden(
                "a package token has no user to scope a token to".into(),
            ));
        };
        Ok(Self { user, caller })
    }
}

#[derive(Deserialize)]
struct PackageTokenRequest {
    package: String,
}

#[derive(Serialize)]
struct PackageTokenResponse {
    token: String,
    /// Seconds until it expires; relative, so the browser's clock doesn't matter.
    expires_in: u64,
    package: String,
    user: AuthUserView,
}

#[derive(Serialize)]
struct AuthUserView {
    id: i64,
    username: String,
}

/// Mints a token for the caller's user inside `package` (an installed package or a connected dev
/// tunnel), for the package's page in an iframe. The shell calls it with the user JWT, and a
/// package page embedding another package's page with its own scoped token.
async fn package_token(
    PageUser { user, caller }: PageUser,
    State(state): State<AppState>,
    Json(req): Json<PackageTokenRequest>,
) -> Result<Json<PackageTokenResponse>, ApiError> {
    if state.packages.upstream(&req.package).is_none() && !state.tunnels.contains(&req.package) {
        return Err(ApiError::NotFound);
    }
    let token = state
        .jwt
        .issue_scoped(user.id, &user.username, &req.package)
        .map_err(ApiError::internal)?;
    tracing::debug!(package = req.package, by = %caller, "issued package-scoped token");
    Ok(Json(PackageTokenResponse {
        token,
        expires_in: jwt::SCOPED_TOKEN_TTL.as_secs(),
        package: req.package,
        user: AuthUserView {
            id: user.id,
            username: user.username,
        },
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::Request;

    use super::*;
    use crate::db;

    struct Tokens {
        db: SqlitePool,
        jwt: Jwt,
    }

    impl AuthState for Tokens {
        fn db(&self) -> &SqlitePool {
            &self.db
        }

        fn jwt(&self) -> &Jwt {
            &self.jwt
        }
    }

    #[tokio::test]
    async fn only_a_signed_in_user_opens_packages_pages() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::connect(&dir.path().join("system.db")).await.unwrap();
        db::migrate(&db).await.unwrap();
        users::upsert(&db, "alice", "hash").await.unwrap();
        let alice = users::find_by_username(&db, "alice")
            .await
            .unwrap()
            .unwrap();
        let state = Tokens {
            db,
            jwt: Jwt::new(b"test secret"),
        };
        let open = async |token: &str| {
            let request = Request::get("/").header(AUTHORIZATION, format!("Bearer {token}"));
            let mut parts = request.body(()).unwrap().into_parts().0;
            PageUser::from_request_parts(&mut parts, &state)
                .await
                .map(|page| page.user.id)
        };

        let shell = state.jwt.issue(&alice).unwrap();
        let page = state.jwt.issue_scoped(alice.id, "alice", "agent").unwrap();
        for token in [shell, page] {
            assert_eq!(open(&token).await.unwrap(), alice.id);
        }

        let api_token = api_tokens::issue(&state.db, alice.id, "script")
            .await
            .unwrap()
            .token;
        let package = package_tokens::issue(&state.db, "demo").await.unwrap();
        for token in [api_token, package] {
            assert!(matches!(open(&token).await, Err(ApiError::Forbidden(_))));
        }
        assert!(matches!(
            open("bxu_unknown").await,
            Err(ApiError::Unauthorized)
        ));
    }
}
