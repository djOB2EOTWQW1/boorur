mod common;

use std::num::NonZeroU32;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use booru_api::yandere::{self, YandereProvider, YandereTransport};
use booru_core::{
    DownloadUnavailable, PageRequest, Post, PostId, PostPage, Provider, ProviderError, Rating,
    RatingSelection, SearchQuery, SiteId, SkipReason, SkippedPost, Tag, TagSuggestion,
    search_posts,
};
use common::{check_search, check_suggestions};
use reqwest::{Response, Url};
use serde_json::{Value, json};

const POSTS: &[u8] = include_bytes!("fixtures/yandere/posts.json");
const TAGS: &[u8] = include_bytes!("fixtures/yandere/tags.json");
const POST_URL: &str = "https://yande.re/post.json?tags=landscape+rating%3As&page=1&limit=2&api_version=2&include_tags=1";
const TAG_URL: &str = "https://yande.re/tag.json?name=landsc*&order=count&limit=3";

struct Replay {
    url: String,
    reply: Mutex<Option<Result<Response, ProviderError>>>,
}

#[async_trait]
impl YandereTransport for Replay {
    async fn get_response(&self, url: Url) -> Result<Response, ProviderError> {
        assert_eq!(url.as_str(), self.url);
        self.reply
            .lock()
            .unwrap()
            .take()
            .expect("unexpected request")
    }
}

fn provider(url: &str, reply: Result<Response, ProviderError>) -> YandereProvider<Replay> {
    YandereProvider::with_transport(Replay {
        url: url.into(),
        reply: Mutex::new(Some(reply)),
    })
}

fn replay(url: &str, bytes: Vec<u8>) -> YandereProvider<Replay> {
    provider(url, Ok(http::Response::new(bytes).into()))
}

fn tag(name: &str) -> Tag {
    Tag::new(name).unwrap()
}

fn search() -> SearchQuery {
    SearchQuery::new(vec![tag("landscape")])
}

fn page(number: u32, size: u32) -> PageRequest {
    PageRequest {
        number: number.try_into().unwrap(),
        size: size.try_into().unwrap(),
    }
}

#[tokio::test]
async fn recorded_search_maps_posts_in_order_with_both_links() {
    let adapter = replay(POST_URL, POSTS.into());
    let site = SiteId::new("yande.re").unwrap();
    assert_eq!(adapter.site_id(), &site);
    assert_eq!(adapter.capabilities(), yandere::capabilities());
    let expected_post = |number, tags: &str, preview: &str, original: &str| {
        Post::new(
            PostId {
                site: site.clone(),
                number,
            },
            tags.split_whitespace().map(tag).collect(),
            Rating::Safe,
            Some(preview.into()),
            Some(original.into()),
        )
    };
    let posts = vec![
        expected_post(
            1273228,
            "heels landscape maid shii_(kairi-t-k0317)",
            "https://assets.yande.re/data/preview/a3/38/a33847df73f824251f6fe27ce33087d8.jpg",
            "https://files.yande.re/image/a33847df73f824251f6fe27ce33087d8/yande.re%201273228%20heels%20landscape%20maid%20shii_%28kairi-t-k0317%29.png",
        ),
        expected_post(
            1273128,
            "animal_ears christmas goddess_of_victory:_nikke horns landscape sword tagme",
            "https://assets.yande.re/data/preview/24/93/2493901537f92a10e2c0115a601f57a7.jpg",
            "https://files.yande.re/image/2493901537f92a10e2c0115a601f57a7/yande.re%201273128%20animal_ears%20christmas%20goddess_of_victory%3A_nikke%20horns%20landscape%20sword%20tagme.jpg",
        ),
    ];
    check_search(
        &adapter,
        &search(),
        page(1, 2),
        Ok(PostPage {
            posts,
            skipped: vec![],
            has_next: true,
        }),
    )
    .await;
}

#[tokio::test]
async fn application_search_with_no_tags_filters_previews_in_source_order() {
    let mut rows: Vec<Value> = serde_json::from_slice(POSTS).unwrap();
    let mut hidden = rows[0].clone();
    hidden["rating"] = json!("e");
    hidden["id"] = json!(1);
    hidden["preview_url"] = json!("https://example.invalid/hidden.jpg");
    rows.insert(1, hidden);
    for (ratings, filter, last_code) in [
        (RatingSelection::Default, "rating%3As", "s"),
        (
            RatingSelection::Explicit([Rating::Safe, Rating::Questionable].into_iter().collect()),
            "-rating%3Ae",
            "q",
        ),
    ] {
        rows[2]["rating"] = json!(last_code);
        let query = SearchQuery {
            tags: vec![],
            ratings,
        };
        let url = format!(
            "https://yande.re/post.json?tags={filter}&page=1&limit=3&api_version=2&include_tags=1"
        );
        let provider = replay(&url, serde_json::to_vec(&rows).unwrap());
        let result = search_posts(&provider, &query, page(1, 3)).await.unwrap();
        assert!(result.has_next);
        assert!(result.skipped.is_empty());
        let previews: Vec<_> = result.posts.iter().map(Post::preview_url).collect();
        assert_eq!(
            previews,
            [
                rows[0]["preview_url"].as_str(),
                rows[2]["preview_url"].as_str()
            ]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn application_autocomplete_reuses_recorded_suggestions() {
    common::check_autocomplete(
        replay(TAG_URL, TAGS.into()),
        vec![TagSuggestion {
            category: None,
            name: tag("landscape"),
            post_count: Some(6786),
        }],
    )
    .await;
}

#[tokio::test]
async fn recorded_suggestions_map_names_and_counts() {
    let adapter = replay(TAG_URL, TAGS.into());
    check_suggestions(
        &adapter,
        "landsc",
        3.try_into().unwrap(),
        Ok(vec![TagSuggestion {
            category: None,
            name: tag("landscape"),
            post_count: Some(6786),
        }]),
    )
    .await;
}

#[tokio::test]
async fn unknown_ratings_preserve_diagnostics_and_source_page_length() {
    let mut rows: Vec<Value> = serde_json::from_slice(POSTS).unwrap();
    rows[0]["rating"] = json!("?");
    rows[1]["rating"] = json!("");
    rows[1].as_object_mut().unwrap().remove("id");
    let adapter = replay(POST_URL, serde_json::to_vec(&rows).unwrap());
    check_search(
        &adapter,
        &search(),
        page(1, 2),
        Ok(PostPage {
            posts: vec![],
            skipped: vec![
                SkippedPost {
                    id: Some(1273228),
                    reason: SkipReason::UnknownRating { code: "?".into() },
                },
                SkippedPost {
                    id: None,
                    reason: SkipReason::UnknownRating { code: "".into() },
                },
            ],
            has_next: true,
        }),
    )
    .await;
    let second = replay(
        "https://yande.re/post.json?tags=landscape+rating%3As&page=2&limit=2&api_version=2&include_tags=1",
        b"[]".into(),
    );
    check_search(&second, &search(), page(2, 2), Ok(PostPage::default())).await;
}

#[tokio::test]
async fn optional_links_are_independent_on_short_pages() {
    let rows: Vec<Value> = serde_json::from_slice(POSTS).unwrap();
    for (preview, original) in [(true, false), (false, true), (false, false)] {
        let mut row = rows[0].clone();
        if !preview {
            row["preview_url"] = Value::Null;
        }
        if !original {
            row.as_object_mut().unwrap().remove("file_url");
        }
        let adapter = replay(POST_URL, serde_json::to_vec(&[row]).unwrap());
        let result = adapter.search(&search(), page(1, 2)).await.unwrap();
        assert!(!result.has_next);
        assert!(result.skipped.is_empty());
        let [post] = result.posts.as_slice() else {
            panic!("expected one post")
        };
        assert_eq!(post.preview_url().is_some(), preview);
        assert_eq!(
            post.download_url().err(),
            (!original).then_some(DownloadUnavailable::MissingOriginalUrl)
        );
    }
}

#[tokio::test]
async fn explicit_ratings_and_special_characters_reach_the_query() {
    use Rating::{Explicit, Questionable, Safe};
    for (ratings, filter) in [
        (vec![Safe], "+rating%3As"),
        (vec![Questionable], "+rating%3Aq"),
        (vec![Explicit], "+rating%3Ae"),
        (vec![Safe, Questionable], "+-rating%3Ae"),
        (vec![Safe, Explicit], "+-rating%3Aq"),
        (vec![Questionable, Explicit], "+-rating%3As"),
        (vec![Safe, Questionable, Explicit], ""),
    ] {
        let query = SearchQuery {
            tags: vec![tag("a&b"), tag("c+d")],
            ratings: RatingSelection::Explicit(ratings.into_iter().collect()),
        };
        let url = format!(
            "https://yande.re/post.json?tags=a%26b+c%2Bd{filter}&page=2&limit=1&api_version=2&include_tags=1"
        );
        check_search(
            &replay(&url, b"[]".into()),
            &query,
            page(2, 1),
            Ok(PostPage::default()),
        )
        .await;
    }
    for ratings in [vec![], vec![Rating::General, Rating::Sensitive]] {
        let query = SearchQuery {
            ratings: RatingSelection::Explicit(ratings.into_iter().collect()),
            ..search()
        };
        check_search(
            &replay("no request expected", vec![]),
            &query,
            page(1, 2),
            Ok(PostPage::default()),
        )
        .await;
    }
}

#[tokio::test]
async fn prefix_limit_order_and_optional_count_are_preserved() {
    let body = json!([
        {"name":"miss"}, {"name":"a&b2","count":0}, {"name":"a&b1"}, {"name":"a&b3","count":7}
    ]);
    let adapter = replay(
        "https://yande.re/tag.json?name=a%26b*&order=count&limit=2",
        serde_json::to_vec(&body).unwrap(),
    );
    check_suggestions(
        &adapter,
        "a&b",
        2.try_into().unwrap(),
        Ok(vec![
            TagSuggestion {
                category: None,
                name: tag("a&b2"),
                post_count: Some(0),
            },
            TagSuggestion {
                category: None,
                name: tag("a&b1"),
                post_count: None,
            },
        ]),
    )
    .await;
}

#[tokio::test]
async fn http_and_transport_errors_use_the_shared_contract() {
    for (status, retry, expected) in [
        (401, None, ProviderError::AccessDenied { status: Some(401) }),
        (403, None, ProviderError::AccessDenied { status: Some(403) }),
        (
            429,
            Some("7"),
            ProviderError::RateLimited {
                retry_after: Some(Duration::from_secs(7)),
            },
        ),
        (
            429,
            Some("Sun, 06 Nov 1994 08:49:37 GMT"),
            ProviderError::RateLimited {
                retry_after: Some(Duration::ZERO),
            },
        ),
        (
            429,
            Some("unknown"),
            ProviderError::RateLimited { retry_after: None },
        ),
        (429, None, ProviderError::RateLimited { retry_after: None }),
        (
            500,
            None,
            ProviderError::Http {
                status: 500,
                retry_after: None,
            },
        ),
    ] {
        let mut response = http::Response::builder().status(status);
        if let Some(value) = retry {
            response = response.header("retry-after", value);
        }
        let adapter = provider(POST_URL, Ok(response.body("").unwrap().into()));
        check_search(&adapter, &search(), page(1, 2), Err(expected)).await;
    }
    let failure = ProviderError::Transport(booru_core::TransportKind::Other);
    check_suggestions(
        &provider(TAG_URL, Err(failure.clone())),
        "landsc",
        3.try_into().unwrap(),
        Err(failure),
    )
    .await;
}

#[tokio::test]
async fn invalid_payloads_fail_the_call() {
    for bytes in [
        b"{".as_slice(),
        b"{}",
        br#"[{"rating":"s"}]"#,
        br#"[{"id":1}]"#,
        b"[{}, {}, {}]",
    ] {
        let result = replay(POST_URL, bytes.into())
            .search(&search(), page(1, 2))
            .await;
        assert!(matches!(result, Err(ProviderError::InvalidResponse(_))));
    }
    let adapter = replay(TAG_URL, br#"[{"name":"landsc ape"}]"#.to_vec());
    assert!(matches!(
        adapter.suggest_tags("landsc", 3.try_into().unwrap()).await,
        Err(ProviderError::InvalidResponse(_))
    ));
}

#[tokio::test]
#[ignore = "manual yande.re contract check, two spaced anonymous requests"]
async fn live_yandere_contract() {
    let adapter = YandereProvider::new().unwrap();
    let result = adapter.search(&search(), page(1, 2)).await.unwrap();
    assert!(!result.posts.is_empty());
    assert!(result.posts.len() + result.skipped.len() <= 2);
    for post in result.posts {
        assert_eq!(&post.id.site, adapter.site_id());
        assert_eq!(post.rating, Rating::Safe);
        assert!(post.tags.iter().any(|t| t.name == tag("landscape")));
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    let tags = adapter
        .suggest_tags("landsc", NonZeroU32::MIN)
        .await
        .unwrap();
    assert_eq!(tags.len(), 1);
    assert!(tags[0].name.as_str().starts_with("landsc"));
}

#[tokio::test]
async fn facade_exposes_yandere_fixture_as_selectable_posts() {
    common::facade::check_page(
        replay(POST_URL, POSTS.into()),
        &search(),
        page(1, 2),
        &[1273228, 1273128],
    )
    .await;
}

#[tokio::test]
async fn separate_sample_is_available_for_display() {
    let mut rows: Value = serde_json::from_slice(POSTS).unwrap();
    rows[0]["sample_url"] = "https://example.test/sample.jpg".into();
    let result = replay(POST_URL, rows.to_string().into_bytes())
        .search(&search(), page(1, 2))
        .await
        .unwrap();
    assert_eq!(
        result.posts[0].sample_url(),
        Some("https://example.test/sample.jpg")
    );
    assert_eq!(result.posts[1].sample_url(), None);
}

#[tokio::test]
async fn search_identifies_video_from_the_original_file_format() {
    use booru_core::{MediaFormat, MediaKind};

    let response = json!([
        {"id": 1, "rating": "s", "tags": "", "file_ext": "webm",
         "preview_url": "https://example.test/preview.jpg", "file_url": "https://example.test/1"},
        {"id": 2, "rating": "s", "tags": "video animation",
         "preview_url": "https://example.test/preview.jpg", "file_url": "https://example.test/2.mp4"}
    ]);
    let result = replay(POST_URL, response.to_string().into_bytes())
        .search(&search(), page(1, 2))
        .await
        .unwrap();
    assert_eq!(result.posts[0].media.kind, Some(MediaKind::Video));
    assert_eq!(result.posts[0].media.format, Some(MediaFormat::WebM));
    assert_eq!(result.posts[1].media.kind, None);
}

#[tokio::test]
async fn malformed_field_never_leaves_response_data_in_the_error() {
    let mut rows: Value = serde_json::from_slice(POSTS).unwrap();
    rows[0]["id"] = "https://example.test/secret?tags=private".into();
    let err = replay(POST_URL, rows.to_string().into_bytes())
        .search(&search(), page(1, 2))
        .await
        .unwrap_err();
    assert!(!format!("{err:?} {err}").contains("private"));
}

#[tokio::test]
async fn untrusted_response_causes_are_distinct() {
    use booru_core::Operation;
    let mut missing: Value = serde_json::from_slice(POSTS).unwrap();
    missing[0].as_object_mut().unwrap().remove("rating");
    for (bytes, expected) in [
        (POSTS[..10].to_vec(), "decode"),
        (missing.to_string().into_bytes(), "missing_field"),
    ] {
        let err = replay(POST_URL, bytes)
            .search(&search(), page(1, 2))
            .await
            .unwrap_err();
        assert_eq!(err.diagnostic(Operation::Search).code(), expected);
    }
    let busy = http::Response::builder()
        .status(503)
        .header("Retry-After", "3")
        .body("private")
        .unwrap();
    let d = provider(POST_URL, Ok(busy.into()))
        .search(&search(), page(1, 2))
        .await
        .unwrap_err()
        .diagnostic(Operation::Search);
    assert_eq!(d.code(), "server");
    assert_eq!(d.status, Some(503));
    assert_eq!(d.retry_after, Some(Duration::from_secs(3)));
}

#[tokio::test]
async fn required_fields_are_distinct_from_invalid_values() {
    use booru_core::ResponseIssue;
    let mut posts: Value = serde_json::from_slice(POSTS).unwrap();
    let mut tags: Value = serde_json::from_slice(TAGS).unwrap();
    posts[0].as_object_mut().unwrap().remove("tags");
    tags[0].as_object_mut().unwrap().remove("name");
    for issue in [ResponseIssue::MissingField, ResponseIssue::Invalid] {
        let adapter = replay(POST_URL, posts.to_string().into_bytes());
        assert_eq!(
            adapter.search(&search(), page(1, 2)).await,
            Err(ProviderError::InvalidResponse(issue))
        );
        let adapter = replay(TAG_URL, tags.to_string().into_bytes());
        assert_eq!(
            adapter
                .suggest_tags("landsc", NonZeroU32::new(3).unwrap())
                .await,
            Err(ProviderError::InvalidResponse(issue))
        );
        posts[0]["tags"] = Value::Null;
        tags[0]["name"] = Value::Null;
    }
}
