use crate::RatingMappingError;
use booru_core::{Rating, SiteCapabilities};

/// Numeric ceilings remain unknown until verified for the site's endpoints.
pub fn capabilities() -> SiteCapabilities {
    SiteCapabilities::default()
}

pub fn map_rating(code: &str) -> Result<Rating, RatingMappingError> {
    match code {
        "s" => Ok(Rating::Safe),
        "q" => Ok(Rating::Questionable),
        "e" => Ok(Rating::Explicit),
        _ => Err(RatingMappingError {
            site: "yande.re",
            code: code.to_owned(),
        }),
    }
}
