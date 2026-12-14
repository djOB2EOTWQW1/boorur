use crate::RatingMappingError;
use booru_core::Rating;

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
