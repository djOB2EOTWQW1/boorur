use crate::RatingMappingError;
use booru_core::{Rating, SearchTagLimit, SiteCapabilities};
use std::num::NonZeroU32;

/// Access used by this provider session. Unknown is for an unclassified account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAccess {
    Anonymous,
    Member,
    GoldOrAbove,
    Unknown,
}

/// Limits from Danbooru's help:users and help:api.
pub fn capabilities(access: AccountAccess) -> SiteCapabilities {
    let search_tag_limit = match access {
        AccountAccess::Anonymous => SearchTagLimit::Maximum(NonZeroU32::new(2).unwrap()),
        AccountAccess::Member => SearchTagLimit::Maximum(NonZeroU32::new(3).unwrap()),
        AccountAccess::GoldOrAbove => SearchTagLimit::Unlimited,
        AccountAccess::Unknown => SearchTagLimit::Unknown,
    };
    SiteCapabilities {
        search_tag_limit,
        max_page_size: NonZeroU32::new(200),
        ..SiteCapabilities::default()
    }
}

pub fn map_rating(code: &str) -> Result<Rating, RatingMappingError> {
    match code {
        "g" => Ok(Rating::General),
        "s" => Ok(Rating::Sensitive),
        "q" => Ok(Rating::Questionable),
        "e" => Ok(Rating::Explicit),
        _ => Err(RatingMappingError {
            site: "danbooru",
            code: code.to_owned(),
        }),
    }
}
