use crate::RatingMappingError;
use booru_core::Rating;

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
