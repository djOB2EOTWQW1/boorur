use booru_core::{
    Post, PostId, PostPage, Rating, RatingSelection, SiteId, Tag, blacklist::*, visibility::Feed,
};

fn post(site: &SiteId, n: u64, rating: Rating, tags: &[&str]) -> Post {
    Post::new(
        PostId {
            site: site.clone(),
            number: n,
        },
        tags.iter().map(|t| Tag::new(t).unwrap()).collect(),
        rating,
        None,
        None,
    )
}
#[test]
fn intersections_dedupe_and_reveal_in_source_order() {
    let site = SiteId::new("one").unwrap();
    let rules = ["cat", "white"]
        .into_iter()
        .enumerate()
        .map(|(i, s)| Rule {
            id: RuleId(i as u64 + 1),
            scope: Scope::Global,
            enabled: true,
            except: Default::default(),
            expression: Expression::parse(s).unwrap().unwrap(),
        })
        .collect::<Vec<_>>();
    let mut feed = Feed::new(
        ActiveRules::new(site.clone(), true, &rules),
        RatingSelection::Default,
    );
    let p = |n, tags| post(&site, n, Rating::Safe, tags);
    let ids = |f: &Feed| f.visible().map(|s| s.post().id.number).collect::<Vec<_>>();
    assert_eq!(
        feed.append(PostPage {
            posts: vec![p(1, &[]), p(2, &["cat"]), p(3, &["cat", "white"])],
            has_next: true,
            ..Default::default()
        }),
        1
    );
    let retained = feed.visible().next().unwrap();
    assert_eq!(
        feed.append(PostPage {
            posts: vec![
                p(3, &[]),
                p(4, &["white"]),
                p(5, &[]),
                post(&site, 6, Rating::Explicit, &["cat"])
            ],
            ..Default::default()
        }),
        1
    );
    assert_eq!(ids(&feed), [1, 5]);
    assert!(feed.resolve(&retained).is_some());
    assert_eq!(feed.matched_count(), 3);
    assert_eq!(feed.rule_count(RuleId(1)), 2);
    assert_eq!(feed.rule_count(RuleId(2)), 2);
    feed.reveal(true);
    assert_eq!(ids(&feed), [1, 2, 3, 4, 5]);
    let choice = feed.visible().nth(2).unwrap();
    assert_eq!(
        feed.reasons(&choice),
        Some([RuleId(1), RuleId(2)].as_slice())
    );
    feed.reveal(false);
    assert!(feed.resolve(&choice).is_none());
    assert!(feed.hidden(&choice.post().id));
    feed.reveal(true);
    assert!(feed.resolve(&choice).is_none());
    assert!(feed.resolve(&retained).is_some());
}
