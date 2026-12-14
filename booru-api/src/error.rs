#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown rating {code:?} from {site}")]
pub struct RatingMappingError {
    pub site: &'static str,
    pub code: String,
}
