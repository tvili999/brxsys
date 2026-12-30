use std::sync::Arc;

use serde::Serialize;
use sqlx::SqlitePool;

use super::{
    super::{AuthState, Jwt},
    connected_accounts::{self, NewAccount},
    failure::ProviderFailure,
    provider::{Identity, Provider},
};
use crate::{db::utc, error::ApiError, users::User};

#[derive(Clone)]
pub struct Oidc {
    db: SqlitePool,
    jwt: Arc<Jwt>,
    provider: Option<Arc<Provider>>,
}

impl AuthState for Oidc {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

#[derive(Serialize)]
pub struct Connection {
    account_name: String,
    connected_at: String,
}

impl Oidc {
    pub fn new(db: SqlitePool, jwt: Arc<Jwt>, provider: Option<Provider>) -> Self {
        Self {
            db,
            jwt,
            provider: provider.map(Arc::new),
        }
    }

    pub fn provider(&self) -> Result<&Provider, ApiError> {
        self.provider.as_deref().ok_or(ApiError::NotFound)
    }

    pub fn provider_name(&self) -> Option<&str> {
        let provider = self.provider.as_ref()?;
        Some(&provider.settings.name)
    }

    pub fn log_in(&self, identity: &Identity) -> ProviderFailure {
        match identity.is_in_group {
            Some(false) => ProviderFailure::NotInGroup,
            _ => ProviderFailure::NotConnected,
        }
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
        }))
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
