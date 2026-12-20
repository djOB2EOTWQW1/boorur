mod common;

use booru_api::fake::FakeProvider;
use booru_core::{
    PageRequest, Post, PostId, PostPage, Provider, ProviderError, Rating, RatingSelection,
    SearchQuery, SiteId, SkipReason, SkippedPost, Tag, TagSuggestion, search_posts,
};
use common::{check_search, check_suggestions};
use std::num::NonZeroU32;

fn site() -> SiteId {
    SiteId::new("fixture-site").unwrap()
}

fn tag(name: &str) -> Tag {
    Tag::new(name).unwrap()
}

fn page(number: u32, size: u32) -> PageRequest {
    PageRequest {
        number: number.try_into().unwrap(),
        size: size.try_into().unwrap(),
    }
}

#[tokio::test]
async fn search_exposes_posts_skips_and_continuation_independently() {
    let mut provider = FakeProvider::new(site());
    let query = SearchQuery::new(vec![tag("sky")]);
    let first = PostPage {
        posts: vec![Post::new(
            PostId {
                site: site(),
                number: 7,
            },
            vec![tag("sky")],
            Rating::Safe,
            None,
            None,
        )],
        skipped: vec![SkippedPost {
            id: Some(8),
            reason: SkipReason::UnknownRating { code: "?".into() },
        }],
        has_next: true,
    };
    let second = PostPage {
        posts: vec![],
        skipped: vec![SkippedPost {
            id: None,
            reason: SkipReason::UnknownRating {
                code: String::new(),
            },
        }],
        has_next: true,
    };
    provider.set_search(query.clone(), page(1, 2), Ok(first.clone()));
    provider.set_search(query.clone(), page(2, 2), Ok(second.clone()));
    provider.set_search(query.clone(), page(3, 2), Ok(PostPage::default()));
    assert_eq!(provider.site_id(), &site());
    check_search(&provider, &query, page(1, 2), Ok(first)).await;
    check_search(&provider, &query, page(2, 2), Ok(second)).await;
    check_search(&provider, &query, page(3, 2), Ok(PostPage::default())).await;
}

#[tokio::test]
async fn application_search_short_circuits_only_an_empty_selection() {
    let mut provider = FakeProvider::new(site());
    let mut query = SearchQuery::new(vec![]);
    let request = page(1, 1);
    let failure = ProviderError::RateLimited {
        retry_after: Some(std::time::Duration::from_secs(8)),
    };
    provider.set_search(query.clone(), request, Err(failure.clone()));
    assert_eq!(search_posts(&provider, &query, request).await, Err(failure));

    // The fake fails any unconfigured call, including this empty selection.
    query.ratings = RatingSelection::Explicit(Default::default());
    assert_eq!(
        search_posts(&provider, &query, request).await,
        Ok(PostPage::default())
    );
}

#[tokio::test]
async fn search_distinguishes_tags_ratings_and_page_size() {
    let mut provider = FakeProvider::new(site());
    let query = SearchQuery::new(vec![tag("blue_hair")]);
    let empty = SearchQuery {
        ratings: RatingSelection::Explicit(Default::default()),
        ..query.clone()
    };
    let failure = ProviderError::RequestFailed("fixture unavailable".into());
    provider.set_search(query.clone(), page(1, 10), Err(failure.clone()));
    provider.set_search(empty.clone(), page(1, 10), Ok(PostPage::default()));
    check_search(&provider, &query, page(1, 10), Err(failure)).await;
    check_search(&provider, &empty, page(1, 10), Ok(PostPage::default())).await;
    assert!(provider.search(&query, page(1, 1)).await.is_err());
    assert!(
        provider
            .search(&SearchQuery::new(vec![]), page(1, 10))
            .await
            .is_err()
    );
    // Distinguish an unconfigured request from the explicitly configured failure.
    provider.set_search(query.clone(), page(1, 1), Ok(PostPage::default()));
    check_search(&provider, &query, page(1, 1), Ok(PostPage::default())).await;
    assert!(
        provider
            .search(&SearchQuery::new(vec![]), page(1, 1))
            .await
            .is_err()
    );
}

#[tokio::test(start_paused = true)]
async fn application_autocomplete_caches_an_empty_provider_response() {
    let mut provider = FakeProvider::new(site());
    provider.set_suggestions("landsc", NonZeroU32::new(3).unwrap(), Ok(vec![]));
    common::check_autocomplete(provider, vec![]).await;
}

#[tokio::test]
async fn suggestions_preserve_prefix_limit_order_and_optional_count() {
    let mut provider = FakeProvider::new(site());
    let one = NonZeroU32::MIN;
    let two = NonZeroU32::new(2).unwrap();
    let known = TagSuggestion {
        category: None,
        name: tag("blue_hair"),
        post_count: Some(0),
    };
    let unknown = TagSuggestion {
        category: None,
        name: tag("blue_sky"),
        post_count: None,
    };
    provider.set_suggestions("bl", two, Ok(vec![unknown.clone(), known.clone()]));
    provider.set_suggestions("bl", one, Ok(vec![known.clone()]));
    let failure = ProviderError::RequestFailed("suggestions unavailable".into());
    provider.set_suggestions("sky", one, Err(failure.clone()));
    provider.set_suggestions("x", one, Ok(vec![]));
    check_suggestions(&provider, "bl", two, Ok(vec![unknown, known.clone()])).await;
    check_suggestions(&provider, "bl", one, Ok(vec![known])).await;
    check_suggestions(&provider, "sky", one, Err(failure)).await;
    check_suggestions(&provider, "x", one, Ok(vec![])).await;
    assert!(provider.suggest_tags("BL", one).await.is_err());
}

#[tokio::test]
async fn provider_exposes_and_enforces_its_profile_and_preserves_retry_after() {
    use booru_core::{LimitParameter, SearchTagLimit, SiteCapabilities};
    use std::time::Duration;

    let one = NonZeroU32::MIN;
    let caps = SiteCapabilities {
        search_tag_limit: SearchTagLimit::Maximum(one),
        supports_tag_suggestions: false,
        ..SiteCapabilities::default()
    };
    let mut fake = FakeProvider::with_capabilities(site(), caps);
    let valid = SearchQuery::new(vec![tag("sky")]);
    let invalid = SearchQuery::new(vec![tag("sky"), tag("water")]);
    let failure = ProviderError::RateLimited {
        retry_after: Some(Duration::from_secs(8)),
    };
    fake.set_search(valid.clone(), page(1, 1), Err(failure.clone()));
    fake.set_search(invalid.clone(), page(1, 1), Ok(PostPage::default()));
    fake.set_suggestions("sk", one, Ok(vec![]));
    let provider: &dyn Provider = &fake;
    assert_eq!(provider.capabilities(), caps);
    check_search(provider, &valid, page(1, 1), Err(failure)).await;
    check_search(
        provider,
        &invalid,
        page(1, 1),
        Err(ProviderError::LimitExceeded {
            parameter: LimitParameter::SearchTags,
            maximum: one,
            requested: 2,
        }),
    )
    .await;
    check_suggestions(
        provider,
        "sk",
        one,
        Err(ProviderError::UnsupportedOperation {
            operation: "suggest_tags",
        }),
    )
    .await;
}

#[tokio::test]
async fn facade_accepts_fake_provider_and_filters_its_page() {
    let mut provider = FakeProvider::new(site());
    let query = SearchQuery::new(vec![tag("sky")]);
    let request = page(1, 2);
    let posts = [Rating::General, Rating::Explicit]
        .into_iter()
        .enumerate()
        .map(|(i, rating)| {
            Post::new(
                PostId {
                    site: site(),
                    number: 7 + i as u64,
                },
                vec![],
                rating,
                None,
                None,
            )
        })
        .collect();
    provider.set_search(
        query.clone(),
        request,
        Ok(PostPage {
            posts,
            has_next: true,
            skipped: vec![],
        }),
    );
    common::facade::check_page(provider, &query, request, &[7]).await;
}

#[tokio::test(start_paused = true)]
async fn metadata_survives_rating_checks_and_suggestion_cache_across_sites() {
    use booru_core::{MediaKind, TagCategory};
    let mut ids = std::collections::HashSet::new();
    for (site, kind, category) in [
        ("one", MediaKind::Image, TagCategory::Artist),
        ("two", MediaKind::Video, TagCategory::Character),
        (
            "three",
            MediaKind::Animation,
            TagCategory::Other("7".into()),
        ),
    ] {
        let mut provider = FakeProvider::new(SiteId::new(site).unwrap());
        let query = SearchQuery::new(vec![tag("sky")]);
        let mut post = Post::new(
            PostId {
                site: provider.site_id().clone(),
                number: 42,
            },
            vec![tag("sky"), tag("sky")],
            Rating::General,
            None,
            None,
        );
        post.media.kind = Some(kind);
        post.tags[0].category = Some(category.clone());
        let mut blocked = post.clone();
        blocked.id.number = 43;
        blocked.rating = Rating::Explicit;
        provider.set_search(
            query.clone(),
            page(1, 2),
            Ok(PostPage {
                posts: vec![blocked, post],
                ..Default::default()
            }),
        );
        let result = search_posts(&provider, &query, page(1, 2)).await.unwrap();
        let [visible] = result.posts.as_slice() else {
            panic!("expected one visible post")
        };
        assert!(ids.insert(visible.id.clone()));
        assert_eq!(visible.id.number, 42);
        assert_eq!(visible.media.kind, Some(kind));
        assert_eq!(visible.media.size_bytes, None);
        assert_eq!(visible.tags[0].category, Some(category.clone()));
        assert_eq!(visible.tags[1].category, None);
        let suggestions = vec![
            TagSuggestion {
                name: tag("landscape"),
                category: Some(category),
                post_count: Some(0),
            },
            TagSuggestion {
                name: tag("landsc"),
                category: None,
                post_count: None,
            },
        ];
        provider.set_suggestions(
            "landsc",
            NonZeroU32::new(3).unwrap(),
            Ok(suggestions.clone()),
        );
        common::check_autocomplete(provider, suggestions).await;
    }
}
