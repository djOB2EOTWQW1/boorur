//! Shared offline assertions. Each adapter supplies its provider, inputs and fixture expectations.
use booru_core::{PageRequest, PostPage, Provider, ProviderError, SearchQuery, TagSuggestion};
use std::num::NonZeroU32;

pub async fn check_search(
    provider: &dyn Provider,
    query: &SearchQuery,
    page: PageRequest,
    expected: Result<PostPage, ProviderError>,
) {
    let actual = provider.search(query, page).await;
    if let Ok(result) = &actual {
        assert!(result.posts.len() + result.skipped.len() <= page.size.get() as usize);
        assert!(
            result
                .posts
                .iter()
                .all(|post| &post.id.site == provider.site_id())
        );
    }
    assert_eq!(actual, expected);
}

pub async fn check_suggestions(
    provider: &dyn Provider,
    prefix: &str,
    limit: NonZeroU32,
    expected: Result<Vec<TagSuggestion>, ProviderError>,
) {
    let actual = provider.suggest_tags(prefix, limit).await;
    if let Ok(suggestions) = &actual {
        assert!(suggestions.len() <= limit.get() as usize);
    }
    assert_eq!(actual, expected);
}
