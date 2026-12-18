//! One account per site. Both fields live inside the secret, never in the
//! searchable attributes. No file fallback when the system store is locked.
use booru_core::SiteId;
use keyring::Entry;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Serialize, Deserialize)]
pub struct SiteCredentials {
    pub account: String,
    pub api_key: String,
}

#[derive(Debug, Error)]
pub enum CredentialError {
    #[error("no account configured for this site")]
    Missing,
    #[error("system credential store unavailable")]
    Unavailable,
    #[error("invalid site credentials")]
    Invalid,
}

fn entry(site: &SiteId) -> Result<Entry, CredentialError> {
    Entry::new("boorur", site.as_str()).map_err(|_| CredentialError::Unavailable)
}

impl SiteCredentials {
    pub fn load(site: &SiteId) -> Result<Self, CredentialError> {
        let secret = entry(site)?.get_secret().map_err(|e| match e {
            keyring::Error::NoEntry => CredentialError::Missing,
            _ => CredentialError::Unavailable,
        })?;
        serde_json::from_slice(&secret).map_err(|_| CredentialError::Invalid)
    }

    pub fn save(&self, site: &SiteId) -> Result<(), CredentialError> {
        if self.account.trim().is_empty() || self.api_key.trim().is_empty() {
            return Err(CredentialError::Invalid);
        }
        let secret = serde_json::to_vec(self).map_err(|_| CredentialError::Invalid)?;
        entry(site)?
            .set_secret(&secret)
            .map_err(|_| CredentialError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_key_is_rejected_before_accessing_the_store() {
        let credentials = SiteCredentials {
            account: "1".into(),
            api_key: " ".into(),
        };
        assert!(matches!(
            credentials.save(&SiteId::new("example").unwrap()),
            Err(CredentialError::Invalid)
        ));
    }
}
