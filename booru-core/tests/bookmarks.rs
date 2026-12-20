use booru_core::{
    BookmarkFolderId, BookmarkRule, Post, PostId, Rating, SiteId, Tag, suggested_bookmark_folders,
};

#[test]
fn matching_rules_only_suggest_unique_folders_for_the_posts_site() {
    let site = SiteId::new("source").unwrap();
    let other = SiteId::new("other").unwrap();
    let tag = Tag::new("common_tag").unwrap();
    let first = BookmarkFolderId::parse("00000000000000000000000000000001").unwrap();
    let second = BookmarkFolderId::parse("00000000000000000000000000000002").unwrap();
    let post = Post::new(
        PostId {
            site: site.clone(),
            number: u64::MAX,
        },
        vec![tag.clone(), tag.clone()],
        Rating::Safe,
        None,
        None,
    );
    let rules = [
        BookmarkRule {
            folder: first,
            site: Some(other),
            tag: tag.clone(),
        },
        BookmarkRule {
            folder: second,
            site: None,
            tag: tag.clone(),
        },
        BookmarkRule {
            folder: second,
            site: Some(site),
            tag,
        },
    ];
    assert_eq!(suggested_bookmark_folders(&post, &rules), [second]);
}
