use std::sync::Arc;

use super::settings::Settings;

#[derive(Clone)]
pub struct Oidc {
    provider: Option<Arc<Settings>>,
}

impl Oidc {
    pub fn new(provider: Option<Settings>) -> Self {
        Self {
            provider: provider.map(Arc::new),
        }
    }

    pub fn provider_name(&self) -> Option<&str> {
        let provider = self.provider.as_ref()?;
        Some(&provider.name)
    }
}
