use crate::{PageRequest, PostPage, Provider, ProviderError, RatingSelection, Tag};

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

/// Returns one source page, with only posts eligible for display and preview loading.
/// The provider validates site-specific limits and applies its server-side rating filter.
/// Its diagnostics and continuation flag survive even when every post is filtered out.
pub async fn search_posts(
    provider: &dyn Provider,
    query: &SearchQuery,
    page: PageRequest,
) -> Result<PostPage, ProviderError> {
    if matches!(&query.ratings, RatingSelection::Explicit(selected) if selected.is_empty()) {
        return Ok(PostPage::default());
    }

    let mut result = provider.search(query, page).await?;
    retain_allowed_posts(&mut result, query);
    Ok(result)
}

pub(crate) fn retain_allowed_posts(result: &mut PostPage, query: &SearchQuery) {
    result
        .posts
        .retain(|post| query.ratings.allows(post.rating));
}
