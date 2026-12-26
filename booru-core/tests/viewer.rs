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

struct Stream(Option<u64>, usize);
#[async_trait::async_trait]
impl booru_core::OriginalBody for Stream {
    fn content_length(&self) -> Option<u64> {
        self.0
    }
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, booru_core::OriginalError> {
        let n = self.1.min(65536);
        self.1 -= n;
        Ok((n != 0).then(|| vec![0; n]))
    }
}
#[tokio::test]
async fn bounded_even_if_length_is_missing_or_wrong() {
    for step in [Preview, Sample, Original] {
        let limit = if step == Original { 16 << 20 } else { 8 << 20 };
        for (length, size, ok) in [
            (None, limit - 1, true),
            (Some(limit as u64), limit, true),
            (None, limit + 1, false),
            (Some(1), 5, false),
            (Some(limit as u64 + 1), 1, false),
            (None, 0, false),
        ] {
            let result = step.read(Box::new(Stream(length, size))).await;
            assert_eq!(result.is_ok(), ok);
        }
    }
}

#[test]
fn transfer_keeps_original_and_never_fetches_a_lower_version() {
    let p = post(true, true);
    for quality in [
        ViewerQuality::OnDemand,
        ViewerQuality::SampleFirst,
        ViewerQuality::Original,
    ] {
        let mut plan = ViewerRequest::new(&p, quality);
        plan.reuse(Original);
        plan.request_original();
        assert_eq!(plan.next(), None);
    }
    let mut plan = ViewerRequest::new(&p, ViewerQuality::SampleFirst);
    plan.reuse(Sample);
    assert_eq!(plan.collect::<Vec<_>>(), [Original]);
}
