use booru_core::{
    DownloadDate, DownloadOptions, DownloadPlanError, DownloadQuality, DownloadRoot,
    DownloadTemplate, Post, PostId, Rating, SiteId, Tag,
};
use std::path::PathBuf;

fn post(original: Option<&str>, sample: Option<&str>) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("gelbooru").unwrap(),
            number: 5510179,
        },
        vec![],
        Rating::General,
        Some("https://cdn/thumb.jpg".into()),
        original.map(str::to_owned),
    )
    .with_sample(sample.map(str::to_owned))
}

fn options(quality: DownloadQuality, template: DownloadTemplate) -> DownloadOptions {
    DownloadOptions {
        root: DownloadRoot::pictures(std::env::temp_dir()).unwrap(),
        quality,
        template,
    }
}

#[test]
fn preview_selects_the_actual_download_rendition() {
    let both = post(
        Some("https://cdn/original.png?key=ignored"),
        Some("https://cdn/sample.webp"),
    );
    let expected = [
        (DownloadQuality::Original, "png"),
        (DownloadQuality::Sample, "webp"),
    ];
    for (quality, ext) in expected {
        let preview = options(quality, DownloadTemplate::by_site())
            .preview(&both, None, None)
            .unwrap();
        assert_eq!(preview.quality, quality);
        assert!(
            preview
                .path
                .ends_with(format!("boorur/gelbooru/5510179.{ext}"))
        );
    }
    let sample = options(DownloadQuality::Sample, DownloadTemplate::by_site());
    let original_only = post(Some("https://cdn/original.png"), None);
    assert_eq!(
        sample.preview(&original_only, None, None).unwrap().quality,
        DownloadQuality::Original
    );
    let sample_only = post(None, Some("https://cdn/sample.webp"));
    assert_eq!(
        sample.preview(&sample_only, None, None).unwrap().quality,
        DownloadQuality::Sample
    );
    assert!(matches!(
        sample.preview(&post(None, None), None, None),
        Err(DownloadPlanError::MissingSampleAndOriginal)
    ));
    assert!(matches!(
        options(DownloadQuality::Original, DownloadTemplate::by_site()).preview(
            &sample_only,
            None,
            None
        ),
        Err(DownloadPlanError::MissingOriginal)
    ));
}

#[test]
fn template_omits_private_query_and_distinguishes_empty_ordinary_query() {
    let date = DownloadDate::new(2054, 2, 14).unwrap();
    let template = DownloadTemplate::new(&["{site}", "{date}", "{query}"], "{query}/{id}");
    assert!(template.is_err());
    let template = DownloadTemplate::new(&["{site}", "{date}", "{query}"], "{id}").unwrap();
    let opts = options(DownloadQuality::Original, template);
    let post = post(Some("original.png"), None);
    for (query, expected) in [
        (None, "gelbooru/14.02.2054/5510179.png"),
        (Some(&[][..]), "gelbooru/14.02.2054/No tags/5510179.png"),
    ] {
        assert!(
            opts.preview(&post, query, Some(date))
                .unwrap()
                .path
                .ends_with(expected)
        );
    }
    let tag = Tag::new("../sensitive:tag").unwrap();
    let opts = options(
        DownloadQuality::Original,
        DownloadTemplate::new(&[], "{query}").unwrap(),
    );
    assert!(
        opts.preview(&post, Some(&[tag]), None)
            .unwrap()
            .path
            .starts_with(std::env::temp_dir().join("boorur"))
    );
    assert!(
        opts.preview(&post, None, None)
            .unwrap()
            .path
            .ends_with("boorur/5510179.png")
    );
    for segment in ["..", ".", "/nested", r"C:\name", "{unknown}", "{unclosed"] {
        assert!(
            DownloadTemplate::new(&[segment], "{id}").is_err(),
            "{segment}"
        );
    }
    assert!(DownloadRoot::manual(PathBuf::from("relative")).is_err());
}
