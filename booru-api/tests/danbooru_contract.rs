mod common;

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use booru_api::danbooru::{DanbooruProvider, DanbooruTransport};
use booru_core::{
    LimitParameter, PageRequest, Post, PostId, PostPage, Provider, ProviderError, Rating,
    RatingSelection, SearchQuery, SearchTagLimit, SkipReason, SkippedPost, Tag, TagSuggestion,
    search_posts,
};
use common::{check_search, check_suggestions};
use reqwest::{Response, Url};

const PROFILE: &str = "/profile.json?only=level_string,tag_query_limit";
const SEARCH: &str = "/posts.json?tags=landscape+rating%3Ag&page=1&limit=2";
const SUGGEST: &str = "/tags.json?search%5Bname_matches%5D=landsc*&search%5Border%5D=count&limit=3";

struct Exchange {
    target: String,
    reply: Result<Response, ProviderError>,
}

fn ok(target: &str, body: &str) -> Exchange {
    Exchange {
        target: target.into(),
        reply: Ok(http::Response::new(body.to_owned()).into()),
    }
}

struct Replay(Mutex<VecDeque<Exchange>>);

impl Replay {
    fn new(exchanges: impl IntoIterator<Item = Exchange>) -> Self {
        Self(Mutex::new(exchanges.into_iter().collect()))
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert!(
                self.0.get_mut().unwrap().is_empty(),
                "expected another request"
            );
        }
    }
}

#[async_trait]
impl DanbooruTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        let exchange = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected HTTP call");
        assert_eq!(
            url.as_str(),
            format!("https://danbooru.donmai.us{}", exchange.target)
        );
        exchange.reply
    }
}

fn adapter(exchanges: impl IntoIterator<Item = Exchange>) -> DanbooruProvider<Replay> {
    DanbooruProvider::with_transport(Replay::new(exchanges))
}

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

fn page(number: u32, size: u32) -> PageRequest {
    PageRequest {
        number: n(number),
        size: n(size),
    }
}

fn query(tags: &[&str]) -> SearchQuery {
    SearchQuery::new(tags.iter().map(|name| Tag::new(name).unwrap()).collect())
}

#[tokio::test]
async fn anonymous_boundaries_are_checked_before_http() {
    let mut provider = adapter([
        ok(
            "/posts.json?tags=a%26b+c%2Bd+rating%3Ag&page=2&limit=200",
            "[]",
        ),
        ok(
            "/posts.json?tags=tree+-ID%3A1+tree+sky+rating%3Ag&page=1&limit=1",
            "[]",
        ),
    ]);
    provider.refresh_profile().await.unwrap();
    check_search(
        &provider,
        &query(&["a&b", "c+d"]),
        page(2, 200),
        Ok(PostPage::default()),
    )
    .await;
    check_search(
        &provider,
        &query(&["tree", "-ID:1", "tree", "sky"]),
        page(1, 1),
        Ok(PostPage::default()),
    )
    .await;
    for (tags, size, parameter, maximum, requested) in [
        (vec!["a", "b", "c"], 2, LimitParameter::SearchTags, 2, 3),
        (vec!["a"], 201, LimitParameter::PageSize, 200, 201),
    ] {
        check_search(
            &provider,
            &query(&tags),
            page(1, size),
            Err(ProviderError::LimitExceeded {
                parameter,
                maximum: n(maximum),
                requested,
            }),
        )
        .await;
    }
    check_suggestions(
        &provider,
        "",
        n(1001),
        Err(ProviderError::LimitExceeded {
            parameter: LimitParameter::Suggestions,
            maximum: n(1000),
            requested: 1001,
        }),
    )
    .await;
}

#[tokio::test]
async fn authenticated_profile_controls_search_and_refresh() {
    let transport = Replay::new([
        ok(PROFILE, r#"{"level_string":"Member","tag_query_limit":3}"#),
        ok("/posts.json?tags=a+b+c+rating%3Ag&page=1&limit=1", "[]"),
        ok(PROFILE, r#"{"level_string":"Gold","tag_query_limit":null}"#),
        ok("/posts.json?tags=a+b+c+d+rating%3Ag&page=1&limit=1", "[]"),
        ok(PROFILE, r#"{"level_string":"Future","tag_query_limit":3}"#),
        ok("/posts.json?tags=a+b+c+d+rating%3Ag&page=1&limit=1", "[]"),
    ]);
    let mut provider = DanbooruProvider::authenticated_with_transport(transport)
        .await
        .unwrap();
    let three = query(&["a", "b", "c"]);
    let four = query(&["a", "b", "c", "d"]);
    assert_eq!(
        provider.capabilities().search_tag_limit,
        SearchTagLimit::Maximum(n(3))
    );
    check_search(&provider, &three, page(1, 1), Ok(PostPage::default())).await;
    check_search(
        &provider,
        &four,
        page(1, 1),
        Err(ProviderError::LimitExceeded {
            parameter: LimitParameter::SearchTags,
            maximum: n(3),
            requested: 4,
        }),
    )
    .await;
    for expected in [SearchTagLimit::Unlimited, SearchTagLimit::Unknown] {
        provider.refresh_profile().await.unwrap();
        assert_eq!(provider.capabilities().search_tag_limit, expected);
        check_search(&provider, &four, page(1, 1), Ok(PostPage::default())).await;
    }
}

#[tokio::test]
async fn a_denied_profile_propagates_the_error() {
    for status in [401, 403] {
        let denied = || Exchange {
            target: PROFILE.into(),
            reply: Ok(http::Response::builder()
                .status(status)
                .body("")
                .unwrap()
                .into()),
        };
        let open = DanbooruProvider::authenticated_with_transport(Replay::new([denied()])).await;
        assert!(
            matches!(open, Err(ProviderError::AccessDenied {status:Some(value)}) if value==status)
        );
        let mut provider = DanbooruProvider::authenticated_with_transport(Replay::new([
            ok(
                PROFILE,
                r#"{"level_string":"Member","tag_query_limit":null}"#,
            ),
            denied(),
        ]))
        .await
        .unwrap();
        assert_eq!(
            provider.capabilities().search_tag_limit,
            SearchTagLimit::Unlimited
        );
        assert_eq!(
            provider.refresh_profile().await,
            Err(ProviderError::AccessDenied {
                status: Some(status)
            })
        );
        assert_eq!(
            provider.capabilities().search_tag_limit,
            SearchTagLimit::Unknown
        );
    }
}

#[tokio::test]
async fn only_selected_danbooru_ratings_reach_search() {
    use Rating::{Explicit, General, Questionable, Safe, Sensitive};
    for (selected, expected) in [
        (vec![Safe], None),
        (vec![], None),
        (vec![Safe, General], Some("+rating%3Ag")),
        (vec![Sensitive], Some("+rating%3As")),
        (vec![Questionable, Explicit], Some("+rating%3Aq%2Ce")),
        (
            vec![General, Sensitive, Explicit],
            Some("+rating%3Ag%2Cs%2Ce"),
        ),
        (vec![General, Sensitive, Questionable, Explicit], Some("")),
    ] {
        let mut search = query(&["landscape"]);
        search.ratings = RatingSelection::Explicit(selected.into_iter().collect());
        let provider = adapter(expected.map(|filter| {
            ok(
                &format!("/posts.json?tags=landscape{filter}&page=1&limit=2"),
                "[]",
            )
        }));
        check_search(&provider, &search, page(1, 2), Ok(PostPage::default())).await;
    }
    let provider = adapter([ok(
        "/posts.json?tags=%28+tree+or+sky+%29+rating%3Ag&page=1&limit=2",
        "[]",
    )]);
    check_search(
        &provider,
        &query(&["tree", "or", "sky"]),
        page(1, 2),
        Ok(PostPage::default()),
    )
    .await;
}

#[tokio::test]
async fn prefix_is_literal_and_limit_is_encoded() {
    let provider = adapter([ok(
        "/tags.json?search%5Bname_matches%5D=a%5C*%5C%5C%26*&search%5Border%5D=count&limit=1000",
        "[]",
    )]);
    check_suggestions(&provider, r"a*\&", n(1000), Ok(vec![])).await;
}

#[tokio::test]
async fn unknown_ratings_preserve_source_page_length() {
    let provider = adapter([ok(SEARCH, r#"[{"id":12,"rating":"x"},{"rating":""}]"#)]);
    check_search(
        &provider,
        &query(&["landscape"]),
        page(1, 2),
        Ok(PostPage {
            has_next: true,
            posts: vec![],
            skipped: vec![
                SkippedPost {
                    id: Some(12),
                    reason: SkipReason::UnknownRating { code: "x".into() },
                },
                SkippedPost {
                    id: None,
                    reason: SkipReason::UnknownRating { code: "".into() },
                },
            ],
        }),
    )
    .await;
}

#[tokio::test]
async fn failures_preserve_error_categories() {
    let limited = http::Response::builder()
        .status(429)
        .header("Retry-After", "3")
        .body("")
        .unwrap();
    let offline = ProviderError::Transport(booru_core::TransportKind::Other);
    let provider = adapter([
        Exchange {
            target: SEARCH.into(),
            reply: Ok(limited.into()),
        },
        ok(SEARCH, r#"[{"id":1}]"#),
        ok(SUGGEST, "invalid"),
        Exchange {
            target: SUGGEST.into(),
            reply: Err(offline.clone()),
        },
    ]);
    let search = query(&["landscape"]);
    check_search(
        &provider,
        &search,
        page(1, 2),
        Err(ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(3)),
        }),
    )
    .await;
    assert!(matches!(
        provider.search(&search, page(1, 2)).await,
        Err(ProviderError::InvalidResponse(_))
    ));
    assert!(matches!(
        provider.suggest_tags("landsc", n(3)).await,
        Err(ProviderError::InvalidResponse(_))
    ));
    check_suggestions(&provider, "landsc", n(3), Err(offline)).await;
}

const POSTS: &str = include_str!("fixtures/danbooru/posts.json");
const TAGS: &str = include_str!("fixtures/danbooru/tags.json");

#[tokio::test]
async fn application_search_preserves_continuation_after_filtering_a_whole_page() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(POSTS).unwrap();
    let mut first = rows.clone();
    first[0]["rating"] = serde_json::json!("s");
    first[1]["rating"] = serde_json::json!("?");
    let provider = adapter([
        ok(
            "/posts.json?tags=landscape+sky+id%3A%3E0+rating%3Ag&page=1&limit=2",
            &serde_json::to_string(&first).unwrap(),
        ),
        ok(
            "/posts.json?tags=landscape+sky+id%3A%3E0+rating%3Ag&page=2&limit=2",
            &serde_json::to_string(&rows[..1]).unwrap(),
        ),
    ]);
    let search = query(&["landscape", "sky", "id:>0"]);
    assert_eq!(
        search_posts(&provider, &search, page(1, 2)).await.unwrap(),
        PostPage {
            posts: vec![],
            skipped: vec![SkippedPost {
                id: rows[1]["id"].as_u64(),
                reason: SkipReason::UnknownRating { code: "?".into() },
            }],
            has_next: true,
        }
    );
    let last = search_posts(&provider, &search, page(2, 2)).await.unwrap();
    assert!(!last.has_next);
    assert!(last.skipped.is_empty());
    assert_eq!(last.posts.len(), 1);
    assert_eq!(last.posts[0].rating, Rating::General);
    assert_eq!(
        last.posts[0].preview_url(),
        rows[0]["preview_file_url"].as_str()
    );
}

#[tokio::test]
async fn recorded_search_maps_the_complete_page_in_order() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(POSTS).unwrap();
    assert_eq!(rows.len(), 2);
    let provider = adapter([ok(SEARCH, POSTS)]);
    assert_eq!(provider.site_id().as_str(), "danbooru");
    let expected = rows
        .iter()
        .map(|row| {
            assert_eq!(row["rating"], "g");
            Post::new(
                PostId {
                    site: provider.site_id().clone(),
                    number: row["id"].as_u64().unwrap(),
                },
                row["tag_string"]
                    .as_str()
                    .unwrap()
                    .split_whitespace()
                    .map(|name| Tag::new(name).unwrap())
                    .collect(),
                Rating::General,
                row["preview_file_url"].as_str().map(str::to_owned),
                row["file_url"].as_str().map(str::to_owned),
            )
        })
        .collect();
    check_search(
        &provider,
        &query(&["landscape"]),
        page(1, 2),
        Ok(PostPage {
            posts: expected,
            skipped: vec![],
            has_next: true,
        }),
    )
    .await;
}

#[tokio::test]
async fn short_pages_preserve_each_rating_and_independent_links() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(POSTS).unwrap();
    for (code, rating, preview, original) in [
        ("g", Rating::General, true, true),
        ("s", Rating::Sensitive, false, true),
        ("q", Rating::Questionable, true, false),
        ("e", Rating::Explicit, false, false),
    ] {
        let mut row = rows[0].clone();
        row["rating"] = serde_json::json!(code);
        if !preview {
            row["preview_file_url"] = serde_json::Value::Null;
        }
        if !original {
            row.as_object_mut().unwrap().remove("file_url");
        }
        let mut search = query(&["landscape"]);
        search.ratings = RatingSelection::Explicit([rating].into_iter().collect());
        let target = format!("/posts.json?tags=landscape+rating%3A{code}&page=1&limit=2");
        let body = serde_json::to_string(&[row]).unwrap();
        let page = adapter([ok(&target, &body)])
            .search(&search, page(1, 2))
            .await
            .unwrap();
        assert!(!page.has_next);
        assert!(page.skipped.is_empty());
        assert_eq!(page.posts.len(), 1);
        assert_eq!(page.posts[0].rating, rating);
        assert_eq!(page.posts[0].preview_url().is_some(), preview);
        assert_eq!(page.posts[0].download_url().is_ok(), original);
    }
}

#[tokio::test(start_paused = true)]
async fn application_autocomplete_reuses_recorded_suggestions() {
    let expected = [("landscape", 10707), ("landscape_ngw", 2), ("landsc", 0)]
        .into_iter()
        .map(|(name, count)| TagSuggestion {
            category: None,
            name: Tag::new(name).unwrap(),
            post_count: Some(count),
        })
        .collect();
    common::check_autocomplete(adapter([ok(SUGGEST, TAGS)]), expected).await;
}

#[tokio::test]
async fn recorded_suggestions_keep_prefix_order_and_counts() {
    let expected = [("landscape", 10707), ("landscape_ngw", 2), ("landsc", 0)]
        .into_iter()
        .map(|(name, count)| TagSuggestion {
            category: None,
            name: Tag::new(name).unwrap(),
            post_count: Some(count),
        })
        .collect();
    check_suggestions(&adapter([ok(SUGGEST, TAGS)]), "landsc", n(3), Ok(expected)).await;
}

#[tokio::test]
async fn suggestions_enforce_the_prefix_and_limit_and_allow_missing_counts() {
    let mut rows: Vec<serde_json::Value> = serde_json::from_str(TAGS).unwrap();
    let mut missing = rows[0].clone();
    missing.as_object_mut().unwrap().remove("post_count");
    rows[0]["name"] = serde_json::json!("unrelated");
    rows.insert(1, missing);
    let body = serde_json::to_string(&rows).unwrap();
    let target = "/tags.json?search%5Bname_matches%5D=landsc*&search%5Border%5D=count&limit=1";
    check_suggestions(
        &adapter([ok(target, &body)]),
        "landsc",
        n(1),
        Ok(vec![TagSuggestion {
            category: None,
            name: Tag::new("landscape").unwrap(),
            post_count: None,
        }]),
    )
    .await;
}

#[tokio::test]
#[ignore = "manual Danbooru contract check, two spaced anonymous requests"]
async fn live_danbooru_contract() {
    let provider = DanbooruProvider::new().unwrap();
    let result = provider
        .search(&query(&["landscape"]), page(1, 2))
        .await
        .unwrap();
    assert!(!result.posts.is_empty());
    assert!(
        result.posts.iter().all(
            |p| p.rating == Rating::General && p.tags.iter().any(|t| t.as_str() == "landscape")
        )
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    let result = provider.suggest_tags("landsc", n(3)).await.unwrap();
    assert!(!result.is_empty() && result.len() <= 3);
    assert!(result.iter().all(|t| t.name.as_str().starts_with("landsc")));
}

#[tokio::test]
async fn facade_exposes_danbooru_fixture_as_selectable_posts() {
    common::facade::check_page(
        adapter([ok(SEARCH, POSTS)]),
        &query(&["landscape"]),
        page(1, 2),
        &[12763342, 12763331],
    )
    .await;
}

#[tokio::test]
async fn separate_large_file_is_available_for_display() {
    let mut rows: serde_json::Value =
        serde_json::from_slice(include_bytes!("fixtures/danbooru/posts.json")).unwrap();
    rows[0]["large_file_url"] = "https://example.test/large.jpg".into();
    let result = adapter([ok(SEARCH, &rows.to_string())])
        .search(&query(&["landscape"]), page(1, 2))
        .await
        .unwrap();
    assert_eq!(
        result.posts[0].sample_url(),
        Some("https://example.test/large.jpg")
    );
    assert_eq!(result.posts[1].sample_url(), None);
}

#[tokio::test]
async fn search_identifies_video_from_the_original_file_format() {
    use booru_core::{MediaFormat, MediaKind};
    use serde_json::json;

    let response = json!([
        {"id": 1, "rating": "g", "tag_string": "", "file_ext": "mp4",
         "preview_file_url": "https://example.test/preview.jpg", "file_url": "https://example.test/1"},
        {"id": 2, "rating": "g", "tag_string": "animation", "file_ext": "webm"},
        {"id": 3, "rating": "g", "tag_string": "video animation", "file_ext": "gif",
         "preview_file_url": "https://example.test/preview.jpg", "file_url": "https://example.test/3.mp4"},
        {"id": 4, "rating": "g", "tag_string": "video", "file_url": "https://example.test/4.webm"},
        {"id": 5, "rating": "g", "tag_string": "", "file_ext": "jpg",
         "preview_file_url": "https://example.test/preview.jpg"},
        {"id": 6, "rating": "g", "tag_string": "", "file_ext": "future-format"},
        {"id": 7, "rating": "g", "tag_string": "", "file_ext": null},
        {"id": 8, "rating": "g", "tag_string": "", "file_ext": 42}
    ]);
    let result = adapter([ok(
        "/posts.json?tags=landscape+rating%3Ag&page=1&limit=10",
        &response.to_string(),
    )])
    .search(&query(&["landscape"]), page(1, 10))
    .await
    .unwrap();

    assert_eq!(result.posts.len(), 8);
    for (post, expected) in result
        .posts
        .iter()
        .zip([Some(MediaFormat::Mp4), Some(MediaFormat::WebM)])
    {
        assert_eq!(post.media.kind, Some(MediaKind::Video));
        assert_eq!(post.media.format, expected);
    }
    for post in &result.posts[2..] {
        assert_ne!(post.media.kind, Some(MediaKind::Video), "{:?}", post.id);
    }
}

#[tokio::test]
async fn required_fields_are_distinct_from_invalid_values() {
    use booru_core::ResponseIssue;
    let mut posts: serde_json::Value = serde_json::from_str(POSTS).unwrap();
    posts[0].as_object_mut().unwrap().remove("tag_string");
    let mut tags: serde_json::Value = serde_json::from_str(TAGS).unwrap();
    tags[2].as_object_mut().unwrap().remove("name");
    let provider = adapter([
        ok(SEARCH, &posts.to_string()),
        ok(SUGGEST, &tags.to_string()),
    ]);
    let missing = ProviderError::InvalidResponse(ResponseIssue::MissingField);
    assert_eq!(
        provider.search(&query(&["landscape"]), page(1, 2)).await,
        Err(missing.clone())
    );
    assert_eq!(provider.suggest_tags("landsc", n(3)).await, Err(missing));
}
