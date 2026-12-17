use booru_core::{DownloadUnavailable, Post, PostId, Rating, RatingSelection, SiteId, Tag};

fn id(site: &str) -> PostId {
    PostId {
        site: SiteId::new(site).unwrap(),
        number: 42,
    }
}

#[test]
fn post_identity_includes_its_site() {
    assert_ne!(id("yande.re"), id("new-site"));
    assert_eq!(id("new-site"), id("new-site"));
}

#[test]
fn preview_and_download_are_independent_for_allowed_posts() {
    let thumbnail = "https://example.test/preview.jpg";
    let original = "https://example.test/original.png";
    for preview in [None, Some(thumbnail)] {
        for file in [None, Some(original)] {
            let post = Post::new(
                id("new-site"),
                vec![Tag::new("sky").unwrap()],
                Rating::Safe,
                preview.map(String::from),
                file.map(String::from),
            );
            assert!(RatingSelection::default().allows(post.rating));
            assert_eq!(post.preview_url(), preview);
            assert_eq!(
                post.download_url(),
                file.ok_or(DownloadUnavailable::MissingOriginalUrl)
            );
        }
    }
}

#[test]
fn blank_media_links_are_unavailable() {
    let post = Post::new(
        id("test"),
        vec![],
        Rating::General,
        Some(String::new()),
        Some("  ".into()),
    );
    assert_eq!(post.preview_url(), None);
    assert_eq!(
        post.download_url(),
        Err(DownloadUnavailable::MissingOriginalUrl)
    );
}

#[test]
fn sample_must_be_separate_from_preview_and_original() {
    let p = Post::new(
        id("test"),
        vec![],
        Rating::General,
        Some("small".into()),
        Some("full".into()),
    );
    for url in ["small", "full", " ", " full "] {
        assert_eq!(p.clone().with_sample(Some(url.into())).sample_url(), None);
    }
    assert_eq!(
        p.with_sample(Some("large".into())).sample_url(),
        Some("large")
    );
}
