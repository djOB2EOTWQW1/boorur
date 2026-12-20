use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use booru_core::{
    AutocompleteSession, AutocompleteState, PageRequest, PostPage, Provider, ProviderError,
    SearchQuery, SiteCapabilities, SiteId, Tag, TagSuggestion,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{advance, timeout};

type Reply = Result<Vec<TagSuggestion>, ProviderError>;

struct Call {
    prefix: String,
    limit: NonZeroU32,
    reply: oneshot::Sender<Reply>,
}

struct Controlled {
    site: SiteId,
    caps: SiteCapabilities,
    calls: mpsc::UnboundedSender<Call>,
}

#[async_trait]
impl Provider for Controlled {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    fn capabilities(&self) -> SiteCapabilities {
        self.caps
    }

    async fn search(&self, _: &SearchQuery, _: PageRequest) -> Result<PostPage, ProviderError> {
        panic!("unexpected post search")
    }

    async fn suggest_tags(&self, prefix: &str, limit: NonZeroU32) -> Reply {
        let (reply, response) = oneshot::channel();
        self.calls
            .send(Call {
                prefix: prefix.to_owned(),
                limit,
                reply,
            })
            .unwrap();
        response.await.unwrap()
    }
}

struct Field {
    session: AutocompleteSession,
    view: watch::Receiver<AutocompleteState>,
    calls: mpsc::UnboundedReceiver<Call>,
}

impl Field {
    fn new(caps: SiteCapabilities) -> Self {
        let (sender, calls) = mpsc::unbounded_channel();
        let session = AutocompleteSession::new(Arc::new(Controlled {
            site: SiteId::new("mock").unwrap(),
            caps,
            calls: sender,
        }));
        let view = session.subscribe();
        Self {
            session,
            calls,
            view,
        }
    }

    fn input(&mut self, prefix: &str) {
        self.session.set_input(prefix, None);
    }

    async fn call(&mut self, prefix: &str, limit: u32) -> oneshot::Sender<Reply> {
        let call = timeout(Duration::from_secs(1), self.calls.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((call.prefix.as_str(), call.limit.get()), (prefix, limit));
        call.reply
    }

    async fn fetch_empty(&mut self, prefix: &str) {
        self.input(prefix);
        self.call(prefix, 10).await.send(Ok(vec![])).unwrap();
        tick(0).await;
        self.ready(Ok(vec![]));
    }

    fn ready(&self, expected: Reply) {
        assert_eq!(*self.view.borrow(), AutocompleteState::Ready(expected));
    }

    fn no_calls(&mut self) {
        assert!(matches!(
            self.calls.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }
}

async fn tick(ms: u64) {
    advance(Duration::from_millis(ms)).await;
    tokio::task::yield_now().await;
}

fn tags() -> Vec<TagSuggestion> {
    [("land_second", None), ("land_first", Some(0))]
        .into_iter()
        .map(|(name, post_count)| TagSuggestion {
            category: Some(booru_core::TagCategory::Artist),
            name: Tag::new(name).unwrap(),
            post_count,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn debounces_from_last_edit_and_coalesces_normalized_input() {
    let mut field = Field::new(SiteCapabilities::default());
    field.input("la");
    tick(100).await;
    field.input("lan");
    tick(100).await;
    field.input("land");
    tick(249).await;
    field.input("\u{2003}land\t");
    field.no_calls();
    tick(1).await;
    let call = field.calls.try_recv().unwrap();
    assert_eq!((call.prefix.as_str(), call.limit.get()), ("land", 10));
    field.input("land");
    tick(251).await;
    field.no_calls();
    call.reply.send(Ok(tags())).unwrap();
    tick(0).await;
    field.ready(Ok(tags()));
}

#[tokio::test(start_paused = true)]
async fn invalid_input_clears_and_cancels_the_timer() {
    let mut field = Field::new(SiteCapabilities::default());
    for invalid in ["", "\u{2003}", "猫", "猫\u{2003}目"] {
        field.input("AB");
        tick(249).await;
        field.input(invalid);
        field.ready(Ok(vec![]));
        tick(250).await;
        field.no_calls();
    }
    field.input(" \u{2003}猫B ");
    field.call("猫B", 10).await.send(Ok(vec![])).unwrap();
}

#[tokio::test(start_paused = true)]
async fn old_success_or_failure_cannot_replace_newer_or_cleared_input() {
    for old in [
        Ok(vec![]),
        Err(ProviderError::AccessDenied { status: None }),
    ] {
        for clear in [true, false] {
            let mut field = Field::new(SiteCapabilities::default());
            field.input("la");
            let reply = field.call("la", 10).await;
            field.input("land");
            field.call("land", 10).await.send(Ok(tags())).unwrap();
            tick(0).await;
            field.ready(Ok(tags()));
            if clear {
                field.input("");
            }
            reply.send(old.clone()).unwrap();
            tick(0).await;
            field.ready(Ok(if clear { vec![] } else { tags() }));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn returning_to_an_inflight_key_reuses_the_original_request() {
    let mut field = Field::new(SiteCapabilities::default());
    field.input("land");
    let reply = field.call("land", 10).await;
    field.input("other");
    field.input("");
    field.input("land");
    assert_eq!(*field.view.borrow(), AutocompleteState::Pending);
    tick(300).await;
    field.no_calls();
    reply.send(Ok(tags())).unwrap();
    tick(0).await;
    field.ready(Ok(tags()));
}

#[tokio::test(start_paused = true)]
async fn cache_uses_effective_limit_case_and_provider_session() {
    for (maximum, expected_limit) in [(None, 20), (NonZeroU32::new(6), 6)] {
        let caps = SiteCapabilities {
            max_suggestions: maximum,
            ..SiteCapabilities::default()
        };
        for _ in 0..2 {
            let mut field = Field::new(caps);
            field.session.set_input("La", NonZeroU32::new(99));
            field
                .call("La", expected_limit)
                .await
                .send(Ok(tags()))
                .unwrap();
            tick(0).await;
            field.input("");
            field
                .session
                .set_input("La", NonZeroU32::new(expected_limit));
            field.ready(Ok(tags()));
            field.session.set_input("La", NonZeroU32::new(3));
            field.call("La", 3).await.send(Ok(vec![])).unwrap();
            field.session.set_input("la", NonZeroU32::new(3));
            field.call("la", 3).await.send(Ok(vec![])).unwrap();
        }
    }
    let mut field = Field::new(SiteCapabilities {
        supports_tag_suggestions: false,
        ..SiteCapabilities::default()
    });
    field.input("la");
    field.ready(Err(ProviderError::UnsupportedOperation {
        operation: "suggest_tags",
    }));
    tick(250).await;
    field.no_calls();
}

#[tokio::test(start_paused = true)]
async fn empty_success_expires_five_minutes_after_receipt_even_after_a_hit() {
    let mut field = Field::new(SiteCapabilities::default());
    field.input("empty");
    let reply = field.call("empty", 10).await;
    tick(10_000).await;
    reply.send(Ok(vec![])).unwrap();
    tick(0).await;
    tick(299_999).await;
    field.input("empty");
    field.ready(Ok(vec![]));
    tick(1).await;
    field.input("empty");
    assert_eq!(*field.view.borrow(), AutocompleteState::Pending);
    field.call("empty", 10).await.send(Ok(tags())).unwrap();
    tick(0).await;
    field.ready(Ok(tags()));
}

#[tokio::test(start_paused = true)]
async fn cache_evicts_the_least_recently_used_of_128_keys() {
    let mut field = Field::new(SiteCapabilities::default());
    for i in 0..128 {
        field.fetch_empty(&format!("tag{i}")).await;
    }
    field.input("tag0");
    field.ready(Ok(vec![]));
    field.fetch_empty("tag128").await;
    field.input("tag0");
    field.ready(Ok(vec![]));
    field.fetch_empty("tag1").await;
}

#[tokio::test(start_paused = true)]
async fn late_rate_limit_blocks_pending_dispatch_but_allows_cache_hits() {
    let mut field = Field::new(SiteCapabilities::default());
    field.fetch_empty("cached").await;
    field.input("limited");
    let reply = field.call("limited", 10).await;
    field.input("waiting");
    reply
        .send(Err(ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(2)),
        }))
        .unwrap();
    tick(0).await;
    tick(250).await;
    field.ready(Err(ProviderError::RateLimited {
        retry_after: Some(Duration::from_millis(1750)),
    }));
    field.input("cached");
    field.ready(Ok(vec![]));
    tick(1749).await;
    field.input("waiting");
    field.ready(Err(ProviderError::RateLimited {
        retry_after: Some(Duration::from_millis(1)),
    }));
    tick(5000).await;
    field.no_calls();
    field.fetch_empty("waiting").await;
}

#[tokio::test(start_paused = true)]
async fn dropping_a_session_cancels_the_timer_and_its_outstanding_request() {
    let mut field = Field::new(SiteCapabilities::default());
    field.input("active");
    let reply = field.call("active", 10).await;
    field.input("scheduled");
    drop(field.session);
    tick(500).await;
    assert!(reply.is_closed());
    assert!(matches!(
        field.calls.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
    assert!(field.view.has_changed().is_err());
}

#[tokio::test(start_paused = true)]
async fn errors_are_delivered_and_only_explicit_input_retries() {
    let mut field = Field::new(SiteCapabilities::default());
    for error in [
        ProviderError::RateLimited {
            retry_after: Some(Duration::from_secs(1)),
        },
        ProviderError::RateLimited { retry_after: None },
        ProviderError::Transport(booru_core::TransportKind::Other),
    ] {
        field.input("retry");
        field
            .call("retry", 10)
            .await
            .send(Err(error.clone()))
            .unwrap();
        tick(0).await;
        field.ready(Err(error));
        tick(1000).await;
        field.no_calls();
    }
    field.fetch_empty("retry").await;
}
