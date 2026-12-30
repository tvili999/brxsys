use std::sync::Arc;

use serde::Serialize;
use sqlx::SqlitePool;

use super::{
    super::{AuthState, Jwt, password},
    connected_accounts::{self, NewAccount},
    failure::ProviderFailure,
    provider::{Identity, Provider, random_text},
    username::free_username,
};
use crate::{
    db::utc,
    error::ApiError,
    users::{self, User},
};

#[derive(Clone)]
pub struct Oidc {
    db: SqlitePool,
    jwt: Arc<Jwt>,
    provider: Option<Arc<Provider>>,
    admin_username: Arc<str>,
}

impl AuthState for Oidc {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisconnectLock {
    NoPassword,
}

#[derive(Serialize)]
pub struct Connection {
    account_name: String,
    connected_at: String,
    disconnect_lock: Option<DisconnectLock>,
}

impl Oidc {
    pub fn new(
        db: SqlitePool,
        jwt: Arc<Jwt>,
        provider: Option<Provider>,
        admin_username: &str,
    ) -> Self {
        Self {
            db,
            jwt,
            provider: provider.map(Arc::new),
            admin_username: admin_username.into(),
        }
    }

    pub fn provider(&self) -> Result<&Provider, ApiError> {
        self.provider.as_deref().ok_or(ApiError::NotFound)
    }

    pub fn provider_name(&self) -> Option<&str> {
        let provider = self.provider.as_ref()?;
        Some(&provider.settings.name)
    }

    pub async fn log_in(&self, identity: &Identity) -> Result<User, ApiError> {
        if identity.is_in_group == Some(false) {
            return Err(ProviderFailure::NotInGroup.into());
        }
        if let Some(user) = self.connected_user(identity).await? {
            return Ok(user);
        }
        if identity.is_in_group.is_none() {
            return Err(ProviderFailure::NotConnected.into());
        }
        let Identity { issuer, .. } = identity;
        if !connected_accounts::has_username(&self.db, issuer, &self.admin_username).await? {
            return Err(ProviderFailure::AdminNotConnected.into());
        }
        self.create_user(identity).await
    }

    async fn connected_user(&self, identity: &Identity) -> Result<Option<User>, sqlx::Error> {
        let Identity {
            issuer, subject, ..
        } = identity;
        match connected_accounts::user_of(&self.db, issuer, subject).await? {
            Some(id) => users::find_by_id(&self.db, id).await,
            None => Ok(None),
        }
    }

    async fn create_user(&self, identity: &Identity) -> Result<User, ApiError> {
        let unknown_password = password::hash(random_text())
            .await
            .map_err(ApiError::internal)?;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let made_meanwhile =
            connected_accounts::user_of(&mut *tx, &identity.issuer, &identity.subject).await?;
        if let Some(id) = made_meanwhile {
            let user = users::find_by_id(&mut *tx, id).await?;
            return user.ok_or(ApiError::NotFound);
        }
        let username = free_username(&mut tx, &identity.name).await?;
        let user = users::insert_without_password(&mut *tx, &username, &unknown_password).await?;
        connected_accounts::insert(&mut *tx, account_of(user.id, identity)).await?;
        tx.commit().await?;
        tracing::info!(
            user = user.id,
            username,
            "created a user at their first login"
        );
        Ok(user)
    }

    pub async fn connect(&self, user_id: i64, identity: &Identity) -> Result<(), ApiError> {
        if identity.is_in_group == Some(false) {
            return Err(ProviderFailure::NotInGroup.into());
        }
        let Identity {
            issuer, subject, ..
        } = identity;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        match connected_accounts::user_of(&mut *tx, issuer, subject).await? {
            Some(id) if id == user_id => return Ok(()),
            Some(_) => return Err(ProviderFailure::BelongsToAnotherUser.into()),
            None => {}
        }
        if connected_accounts::of_user(&mut *tx, issuer, user_id)
            .await?
            .is_some()
        {
            return Err(ProviderFailure::OtherAccountConnected.into());
        }
        connected_accounts::insert(&mut *tx, account_of(user_id, identity)).await?;
        tx.commit().await?;
        tracing::info!(
            user = user_id,
            "connected an account at the identity provider"
        );
        Ok(())
    }

    pub async fn connection(&self, user: &User) -> Result<Option<Connection>, ApiError> {
        let Some(provider) = &self.provider else {
            return Ok(None);
        };
        let issuer = &provider.settings.issuer;
        let account = connected_accounts::of_user(&self.db, issuer, user.id).await?;
        Ok(account.map(|account| Connection {
            account_name: account.name,
            connected_at: utc(&account.connected_at),
            disconnect_lock: disconnect_lock(user),
        }))
    }

    pub async fn disconnect(&self, user_id: i64) -> Result<(), ApiError> {
        let issuer = &self.provider()?.settings.issuer;
        let user = users::find_by_id(&self.db, user_id)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        if disconnect_lock(&user).is_some() {
            return Err(ApiError::Conflict(
                "you have no password, so you could no longer sign in".into(),
            ));
        }
        if !connected_accounts::delete(&self.db, issuer, user_id).await? {
            return Err(ApiError::NotFound);
        }
        tracing::info!(
            user = user_id,
            "disconnected the account at the identity provider"
        );
        Ok(())
    }
}

fn account_of(user_id: i64, identity: &Identity) -> NewAccount<'_> {
    NewAccount {
        user_id,
        issuer: &identity.issuer,
        subject: &identity.subject,
        name: &identity.name,
    }
}

fn disconnect_lock(user: &User) -> Option<DisconnectLock> {
    (!user.has_password).then_some(DisconnectLock::NoPassword)
}
