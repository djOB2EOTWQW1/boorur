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
    feed.append(PostPage {
        posts: (6..=43).map(|n| p(n, &[])).collect(),
        ..Default::default()
    });
    assert_eq!(feed.total_count(), 43);
    assert_eq!(feed.visible().count(), 40);
    assert_eq!(feed.matched_count(), 3);
    assert_eq!(feed.rule_count(RuleId(1)), 2);
    assert_eq!(feed.rule_count(RuleId(2)), 2);
    feed.reveal(true);
    assert_eq!(ids(&feed), (1..=43).collect::<Vec<_>>());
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

#[test]
fn replacing_rules_preserves_other_visible_selections_and_site_boundaries() {
    let site = SiteId::new("one").unwrap();
    let other = SiteId::new("two").unwrap();
    let old = ActiveRules::new(site.clone(), true, &[]);
    let mut feed = Feed::new(old.clone(), RatingSelection::Default);
    assert_eq!(
        feed.append(PostPage {
            posts: vec![
                post(&other, 1, Rating::Safe, &["cat"]),
                post(&site, 1, Rating::Safe, &["cat"]),
                post(&site, 2, Rating::Safe, &["dog"]),
            ],
            ..Default::default()
        }),
        2
    );
    let shown = feed.visible().collect::<Vec<_>>();
    let rule = Rule {
        id: RuleId(1),
        scope: Scope::Global,
        enabled: true,
        except: Default::default(),
        expression: Expression::parse("cat").unwrap().unwrap(),
    };
    assert!(!feed.replace_rules(ActiveRules::new(other, true, std::slice::from_ref(&rule))));
    assert!(feed.replace_rules(ActiveRules::new(site, true, &[rule])));
    assert!(feed.resolve(&shown[0]).is_none());
    assert!(feed.resolve(&shown[1]).is_some());
    assert_eq!(feed.matched_count(), 1);
    assert!(feed.replace_rules(old));
    assert!(feed.resolve(&shown[0]).is_none());
    assert_eq!(feed.matched_count(), 0);
    assert_eq!(feed.visible().count(), 2);
}
