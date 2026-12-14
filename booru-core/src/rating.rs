use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rating {
    Safe,
    General,
    Sensitive,
    Questionable,
    Explicit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum RatingSelection {
    #[default]
    Default,
    /// An empty set deliberately excludes every rating.
    Explicit(BTreeSet<Rating>),
}

impl RatingSelection {
    pub fn allows(&self, rating: Rating) -> bool {
        match self {
            Self::Default => matches!(rating, Rating::Safe | Rating::General),
            Self::Explicit(selected) => selected.contains(&rating),
        }
    }
}
