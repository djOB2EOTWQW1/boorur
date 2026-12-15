//! Shared offline assertions. Each adapter supplies its provider, inputs and fixture expectations.
use booru_core::{PageRequest, PostPage, Provider, ProviderError, SearchQuery, TagSuggestion};
use std::num::NonZeroU32;

pub async fn check_autocomplete(provider: impl Provider + 'static, expected: Vec<TagSuggestion>) {
    use booru_core::{AutocompleteSession, AutocompleteState};
    use std::{sync::Arc, time::Duration};

    let mut session = AutocompleteSession::new(Arc::new(provider));
    let mut view = session.subscribe();
    let limit = NonZeroU32::new(3);
    session.set_input(" landsc ", limit);
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        view.wait_for(|state| matches!(state, AutocompleteState::Ready(_))),
    )
    .await
    .expect("autocomplete timed out")
    .unwrap()
    .clone();
    assert_eq!(result, AutocompleteState::Ready(Ok(expected)));
    session.set_input("", limit);
    session.set_input("landsc", limit);
    assert_eq!(*view.borrow(), result);
}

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

pub mod facade;
