use booru_core::{Post, PostId, Rating, SiteId, ViewerQuality, ViewerRequest, ViewerStep::*};

fn post(sample: bool, original: bool) -> Post {
    Post::new(
        PostId {
            site: SiteId::new("test").unwrap(),
            number: 1,
        },
        vec![],
        Rating::General,
        Some("thumb".into()),
        original.then(|| "original".into()),
    )
    .with_sample(sample.then(|| "sample".into()))
}

#[test]
fn original_requires_demand_or_explicit_policy() {
    for sample in [true, false] {
        for original in [true, false] {
            let p = post(sample, original);
            let mut plan = ViewerRequest::new(&p, ViewerQuality::default());
            assert_eq!(plan.next(), Some(if sample { Sample } else { Preview }));
            assert_eq!(plan.next(), None);
            plan.request_original();
            plan.request_original();
            assert_eq!(plan.next(), original.then_some(Original));
            plan.request_original();
            assert_eq!(plan.next(), None);
            let auto = ViewerRequest::new(&p, ViewerQuality::SampleFirst).collect::<Vec<_>>();
            assert_eq!(
                auto,
                if sample && original {
                    vec![Sample, Original]
                } else if original {
                    vec![Original]
                } else if sample {
                    vec![Sample]
                } else {
                    vec![Preview]
                }
            );
            assert_eq!(
                ViewerRequest::new(&p, ViewerQuality::Original).next(),
                Some(if original {
                    Original
                } else if sample {
                    Sample
                } else {
                    Preview
                })
            );
        }
    }
}
#[test]
fn preview_alias_cannot_trigger_original() {
    let p = Post::new(
        post(false, false).id,
        vec![],
        Rating::General,
        Some("original".into()),
        Some("original".into()),
    );
    assert_eq!(ViewerRequest::new(&p, ViewerQuality::OnDemand).next(), None);
}
