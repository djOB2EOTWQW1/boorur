mod common;
use async_trait::async_trait;
use booru_api::gelbooru::{GelbooruProvider, GelbooruTransport, map_rating};
use booru_core::{
    PageRequest, PostPage, Provider, ProviderError, Rating, RatingSelection, SearchQuery, Tag,
    TagSuggestion, search_posts,
};
use reqwest::{Response, Url};
use std::{num::NonZeroU32, time::Duration};

const POSTS: &str = include_str!("fixtures/gelbooru/posts.json");
const TAGS: &str = include_str!("fixtures/gelbooru/tags.json");
const EMPTY: &str = include_str!("fixtures/gelbooru/empty.json");
const SEARCH: &str = "s=post&limit=2&pid=0&tags=landscape+rating%3Ageneral";
const SUGGEST: &str = "s=tag&limit=3&name_pattern=landsc%25&orderby=count&order=DESC";

struct Replay(&'static str, String, u16);
#[async_trait]
impl GelbooruTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        assert_eq!(
            url.as_str(),
            format!(
                "https://gelbooru.com/index.php?page=dapi&q=index&json=1&{}",
                self.0
            )
        );
        Ok(http::Response::builder()
            .status(self.2)
            .header("Retry-After", "20")
            .header(
                "Content-Type",
                if self.1.starts_with("authentication") {
                    "text/html"
                } else {
                    "application/json"
                },
            )
            .body(self.1.clone())
            .unwrap()
            .into())
    }
}
fn replay(target: &'static str, body: &str) -> GelbooruProvider<Replay> {
    GelbooruProvider::with_transport(Replay(target, body.into(), 200))
}
fn n(i: u32) -> NonZeroU32 {
    NonZeroU32::new(i).unwrap()
}
fn page() -> PageRequest {
    PageRequest {
        number: n(1),
        size: n(2),
    }
}
fn query() -> SearchQuery {
    SearchQuery::new(vec![Tag::new("landscape").unwrap()])
}

#[tokio::test]
async fn authenticated_search_and_media() {
    let provider = replay(SEARCH, POSTS);
    let result = search_posts(&provider, &query(), page()).await.unwrap();
    assert_eq!(result.posts.len(), 2);
    for (post, count) in result.posts.iter().zip([40, 46]) {
        assert_eq!(post.tags.len(), count);
        assert!(post.sample_url().is_some());
        assert!(post.preview_url().is_some());
        assert!(post.download_url().is_ok());
    }
    let first = &result.posts[0];
    assert_eq!(first.rating, Rating::General);
    assert!(first.preview_url().unwrap().contains("/thumbnails/"));
    assert!(first.sample_url().unwrap().contains("/samples/"));
    assert!(first.download_url().unwrap().contains("/images/"));
    common::facade::check_page(provider, &query(), page(), &[15501789, 15501774]).await;
    common::check_search(
        &replay(SEARCH, EMPTY),
        &query(),
        page(),
        Ok(PostPage::default()),
    )
    .await;
}

#[tokio::test]
async fn ranked_prefix_and_session_cache() {
    let expected = [
        ("landscape", 10992),
        ("landscape_ngw", 2),
        ("landschaft", 2),
    ]
    .into_iter()
    .map(|(name, count)| TagSuggestion {
        category: None,
        name: Tag::new(name).unwrap(),
        post_count: Some(count),
    })
    .collect::<Vec<_>>();
    common::check_suggestions(&replay(SUGGEST, TAGS), "landsc", n(3), Ok(expected.clone())).await;
    common::check_autocomplete(replay(SUGGEST, TAGS), expected).await;
    common::check_suggestions(
        &replay(
            "s=tag&limit=3&name_pattern=blue%5C_s%5C%25%25&orderby=count&order=DESC",
            EMPTY,
        ),
        "blue_s%",
        n(3),
        Ok(vec![]),
    )
    .await;
}

#[tokio::test]
async fn ratings_and_paging_preserve_source_boundaries() {
    assert_eq!(map_rating("sensitive"), Ok(Rating::Sensitive));
    assert_eq!(map_rating("questionable"), Ok(Rating::Questionable));
    assert_eq!(map_rating("explicit"), Ok(Rating::Explicit));
    assert!(map_rating("safe").is_err());
    let mut body: serde_json::Value = serde_json::from_str(POSTS).unwrap();
    body["@attributes"]["offset"] = 2.into();
    body["@attributes"]["count"] = 4.into();
    body["post"][0]["rating"] = "explicit".into();
    body["post"][1]["rating"] = "unknown".into();
    let mut q = query();
    q.ratings = RatingSelection::Explicit([Rating::General, Rating::Sensitive].into());
    let provider = replay(
        "s=post&limit=2&pid=1&tags=landscape+-rating%3Aquestionable+-rating%3Aexplicit",
        &body.to_string(),
    );
    let result = search_posts(
        &provider,
        &q,
        PageRequest {
            number: n(2),
            ..page()
        },
    )
    .await
    .unwrap();
    assert!(result.posts.is_empty());
    assert_eq!(result.skipped[0].id, Some(15501774));
    assert!(!result.has_next);
    q.ratings = RatingSelection::Explicit([Rating::Safe].into());
    assert_eq!(
        provider.search(&q, page()).await.unwrap(),
        PostPage::default()
    );
}

#[tokio::test]
async fn credentials_and_failures_are_scoped() {
    for (account, key) in [
        ("0", "key"),
        ("a", "key"),
        ("1", ""),
        ("1", "key&user_id=2"),
    ] {
        assert!(matches!(
            GelbooruProvider::new(account, key),
            Err(ProviderError::AccessDenied { status: None })
        ));
    }
    for (status, expected) in [
        (401, ProviderError::AccessDenied { status: Some(401) }),
        (403, ProviderError::AccessDenied { status: Some(403) }),
        (
            429,
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(20)),
            },
        ),
    ] {
        let provider = GelbooruProvider::with_transport(Replay(SEARCH, String::new(), status));
        common::check_search(&provider, &query(), page(), Err(expected)).await;
    }
    let body = POSTS
        .replace("/images/", "/images/?api_key=bad&")
        .replace("/samples/", "/samples/?user_id=1&");
    let result = replay(SEARCH, &body)
        .search(&query(), page())
        .await
        .unwrap();
    assert!(
        result
            .posts
            .iter()
            .all(|p| p.sample_url().is_none() && p.download_url().is_err())
    );
    let error = replay(SEARCH, "authentication required")
        .search(&query(), page())
        .await
        .unwrap_err();
    assert_eq!(error, ProviderError::AccessDenied { status: Some(200) });
}

#[tokio::test]
async fn required_fields_are_distinct_from_invalid_values() {
    let missing = ProviderError::InvalidResponse(booru_core::ResponseIssue::MissingField);
    for field in ["tags", "count", "offset", "@attributes"] {
        let mut posts: serde_json::Value = serde_json::from_str(POSTS).unwrap();
        let parent = match field {
            "tags" => &mut posts["post"][0],
            "@attributes" => &mut posts,
            _ => &mut posts["@attributes"],
        };
        parent.as_object_mut().unwrap().remove(field).unwrap();
        assert_eq!(
            replay(SEARCH, &posts.to_string())
                .search(&query(), page())
                .await,
            Err(missing.clone())
        );
    }
    let mut tags: serde_json::Value = serde_json::from_str(TAGS).unwrap();
    tags["tag"][0].as_object_mut().unwrap().remove("name");
    assert_eq!(
        replay(SUGGEST, &tags.to_string())
            .suggest_tags("landsc", n(3))
            .await,
        Err(missing)
    );
}

#[tokio::test]
async fn feed_retries_the_same_id_boundary_and_advances_past_filtered_posts() {
    struct Pages(std::sync::Mutex<std::collections::VecDeque<Replay>>);
    #[async_trait]
    impl GelbooruTransport for Pages {
        async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
            let response = self.0.lock().unwrap().pop_front().unwrap();
            response.get_response(url).await
        }
    }

    let row = |id, rating| serde_json::json!({"id": id, "rating": rating, "tags": "landscape"});
    let body = |count, posts| {
        serde_json::json!({
            "@attributes": {"count": count, "offset": 0}, "post": posts
        })
        .to_string()
    };
    let second = "s=post&limit=2&pid=0&tags=landscape+rating%3Ageneral+id%3A%3C90";
    let third = "s=post&limit=2&pid=0&tags=landscape+rating%3Ageneral+id%3A%3C70";
    let transport = Pages(std::sync::Mutex::new(
        [
            Replay(
                SEARCH,
                body(5, vec![row(100, "general"), row(90, "unknown")]),
                200,
            ),
            Replay("s=tag&limit=100&names=landscape",serde_json::json!({"@attributes":{"count":1,"offset":0},"tag":[{"name":"landscape","type":3}]}).to_string(),200),
            Replay(second, "temporarily unavailable".into(), 200),
            Replay(
                second,
                body(3, vec![row(80, "explicit"), row(70, "explicit")]),
                200,
            ),
            Replay(third, body(1, vec![row(60, "general")]), 200),
        ]
        .into(),
    ));
    let provider = GelbooruProvider::with_transport(transport);
    let rules = booru_core::blacklist::ActiveRules::new(provider.site_id().clone(), true, &[]);
    let mut facade = common::facade::search_facade();
    let site = facade.open_site(std::sync::Arc::new(provider));
    site.start_filtered(query(), rules, page().size, true)
        .unwrap();

    let first = site.request_filtered().unwrap().await;
    assert!(site.finish_filtered(first).unwrap().has_next);
    let failure = site.request_filtered().unwrap().await;
    assert!(matches!(
        site.finish_filtered(failure),
        Err(booru_core::FilteredSearchError::Provider(
            ProviderError::InvalidResponse(booru_core::ResponseIssue::Decode)
        ))
    ));
    let visible_ids = |site: &booru_core::SiteSession| {
        site.filtered()
            .unwrap()
            .visible()
            .map(|post| post.post().id.number)
            .collect::<Vec<_>>()
    };
    assert_eq!(visible_ids(site), [100]);

    let retry = site.request_filtered().unwrap().await;
    assert!(site.finish_filtered(retry).unwrap().has_next);
    assert_eq!(visible_ids(site), [100]);
    let last = site.request_filtered().unwrap().await;
    assert!(!site.finish_filtered(last).unwrap().has_next);
    assert_eq!(visible_ids(site), [100, 60]);
    assert!(
        site.filtered()
            .unwrap()
            .visible()
            .all(|p| p.post().tags[0].category == Some(booru_core::TagCategory::Copyright))
    );
}

#[tokio::test]
async fn video_metadata_uses_only_the_original_image_filename() {
    use booru_core::{MediaFormat, MediaKind};
    let body = serde_json::json!({
        "@attributes": {"count": 10, "offset": 0},
        "post": [
            {"id": 1, "rating": "general", "tags": "", "image": "clip.webm"},
            {"id": 2, "rating": "general", "tags": "animation", "image": "clip.v2.MP4"},
            {"id": 3, "rating": "general", "tags": "video", "image": "clip.webm.jpg"},
            {"id": 4, "rating": "general", "tags": "video", "image": "clip.gif"},
            {"id": 5, "rating": "general", "tags": "video", "file_url": "https://img3.gelbooru.com/images/clip.webm"},
            {"id": 6, "rating": "general", "tags": "", "image": null},
            {"id": 7, "rating": "general", "tags": "", "image": 42},
            {"id": 8, "rating": "general", "tags": "", "image": "https://example.org/clip.mp4"},
            {"id": 9, "rating": "general", "tags": "", "image": ".webm"},
            {"id": 10, "rating": "general", "tags": "", "image": "clip.jpg?x=.mp4"}
        ]
    });
    let provider = replay(
        "s=post&limit=10&pid=0&tags=landscape+rating%3Ageneral",
        &body.to_string(),
    );
    let result = search_posts(
        &provider,
        &query(),
        PageRequest {
            number: n(1),
            size: n(10),
        },
    )
    .await
    .unwrap();
    assert_eq!(result.posts.len(), 10);
    for (post, format) in result
        .posts
        .iter()
        .zip([MediaFormat::WebM, MediaFormat::Mp4])
    {
        assert_eq!(post.media.kind, Some(MediaKind::Video));
        assert_eq!(post.media.format, Some(format));
    }
    for post in &result.posts[2..] {
        assert_eq!(post.media, Default::default(), "{:?}", post.id);
    }
}
