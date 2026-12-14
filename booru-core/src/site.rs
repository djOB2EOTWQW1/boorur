use std::fmt;
use thiserror::Error;

/// An adapter-defined key matching `[a-z0-9][a-z0-9._-]*`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SiteId(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("invalid site identifier")]
pub struct InvalidSiteId;

impl SiteId {
    pub fn new(key: &str) -> Result<Self, InvalidSiteId> {
        let alphanumeric = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
        let mut bytes = key.bytes();
        if bytes.next().is_some_and(alphanumeric)
            && bytes.all(|b| alphanumeric(b) || matches!(b, b'.' | b'_' | b'-'))
        {
            Ok(Self(key.to_owned()))
        } else {
            Err(InvalidSiteId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
