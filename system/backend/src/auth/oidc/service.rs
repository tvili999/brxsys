use std::sync::Arc;

use super::{super::Jwt, provider::Provider};
use crate::error::ApiError;

#[derive(Clone)]
pub struct Oidc {
    jwt: Arc<Jwt>,
    provider: Option<Arc<Provider>>,
}

impl Oidc {
    pub fn new(jwt: Arc<Jwt>, provider: Option<Provider>) -> Self {
        Self {
            jwt,
            provider: provider.map(Arc::new),
        }
    }

    pub fn jwt(&self) -> &Jwt {
        &self.jwt
    }

    pub fn provider(&self) -> Result<&Provider, ApiError> {
        self.provider.as_deref().ok_or(ApiError::NotFound)
    }

    pub fn provider_name(&self) -> Option<&str> {
        let provider = self.provider.as_ref()?;
        Some(&provider.settings.name)
    }
}
