use std::num::NonZeroU32;

use crate::ProviderError;

/// A documented absence of a ceiling is distinct from missing information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTagLimit {
    Unknown,
    Maximum(NonZeroU32),
    Unlimited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitParameter {
    SearchTags,
    PageSize,
    Suggestions,
}

/// Effective capabilities for the provider's current access level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteCapabilities {
    pub supports_tag_suggestions: bool,
    pub search_tag_limit: SearchTagLimit,
    /// None means the maximum is unknown.
    pub max_page_size: Option<NonZeroU32>,
    /// None means the maximum is unknown.
    pub max_suggestions: Option<NonZeroU32>,
}

impl Default for SiteCapabilities {
    fn default() -> Self {
        Self {
            // Both operations are part of the original Provider contract.
            supports_tag_suggestions: true,
            search_tag_limit: SearchTagLimit::Unknown,
            max_page_size: None,
            max_suggestions: None,
        }
    }
}

impl SiteCapabilities {
    /// The caller counts conditions according to the site's search syntax.
    pub fn validate_search(
        &self,
        counted_tags: usize,
        page_size: NonZeroU32,
    ) -> Result<(), ProviderError> {
        if let SearchTagLimit::Maximum(max) = self.search_tag_limit {
            check_maximum(LimitParameter::SearchTags, counted_tags, Some(max))?;
        }
        check_maximum(
            LimitParameter::PageSize,
            page_size.get() as usize,
            self.max_page_size,
        )
    }

    pub fn validate_suggestions(&self, requested: NonZeroU32) -> Result<(), ProviderError> {
        if !self.supports_tag_suggestions {
            return Err(ProviderError::UnsupportedOperation {
                operation: "suggest_tags",
            });
        }
        check_maximum(
            LimitParameter::Suggestions,
            requested.get() as usize,
            self.max_suggestions,
        )
    }
}

fn check_maximum(
    parameter: LimitParameter,
    requested: usize,
    maximum: Option<NonZeroU32>,
) -> Result<(), ProviderError> {
    if let Some(maximum) = maximum
        && requested > maximum.get() as usize
    {
        return Err(ProviderError::LimitExceeded {
            parameter,
            maximum,
            requested,
        });
    }
    Ok(())
}
