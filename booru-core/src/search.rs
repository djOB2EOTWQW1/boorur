use crate::{RatingSelection, Tag};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SearchQuery {
    pub tags: Vec<Tag>,
    pub ratings: RatingSelection,
}

impl SearchQuery {
    pub fn new(tags: Vec<Tag>) -> Self {
        Self {
            tags,
            ratings: RatingSelection::default(),
        }
    }
}
