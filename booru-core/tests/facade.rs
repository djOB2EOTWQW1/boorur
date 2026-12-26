use std::{
    num::NonZeroU32,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use booru_core::{
    AppFacade, AutocompleteState, DownloadControl, DownloadError, DownloadState, DownloadStore,
    DownloadStoreError, DownloadUnavailable, Original, OriginalBody, OriginalError, OriginalSource,
    PageRequest, Post, PostId, PostPage, Provider, ProviderError, QueueDownloadStore, Rating,
    RatingSelection, SavedFile, SearchQuery, SiteId, SkipReason, SkippedPost, Tag, TagSuggestion,
    ThumbnailCache, ThumbnailCacheError, ThumbnailError, ThumbnailRequest, ThumbnailSource,
    ThumbnailState,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(3);

type Request<T> = (String, oneshot::Sender<T>);

struct Catalog {
    site: SiteId,
    searches: Mutex<Vec<PageRequest>>,
    suggestions: mpsc::UnboundedSender<Request<Vec<TagSuggestion>>>,
}

impl Catalog {
    fn new(
        name: &str,
    ) -> (
        Arc<Self>,
        mpsc::UnboundedReceiver<Request<Vec<TagSuggestion>>>,
    ) {
        let (suggestions, requests) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                site: SiteId::new(name).unwrap(),
                searches: Mutex::default(),
                suggestions,
            }),
            requests,
        )
    }

    fn post(&self, number: u64, rating: Rating, has_file: bool) -> Post {
        Post::new(
            PostId {
                site: self.site.clone(),
                number,
            },
            vec![],
            rating,
            Some(format!("{}/preview/{number}", self.site)),
            has_file.then(|| format!("{}/original/{number}", self.site)),
        )
        .with_sample(Some(format!("{}/sample/{number}", self.site)))
    }
}

fn skipped() -> SkippedPost {
    SkippedPost {
        id: Some(23),
        reason: SkipReason::UnknownRating { code: "?".into() },
    }
}

#[async_trait]
impl Provider for Catalog {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    async fn search(&self, _: &SearchQuery, page: PageRequest) -> Result<PostPage, ProviderError> {
        self.searches.lock().unwrap().push(page);
        match page.number.get() {
            1 => Ok(PostPage {
                posts: vec![self.post(1, Rating::Explicit, true)],
                skipped: vec![skipped()],
                has_next: true,
            }),
            2 => Ok(PostPage {
                posts: vec![
                    self.post(9, Rating::Safe, true),
                    self.post(1, Rating::Explicit, true),
                    self.post(4, Rating::General, false),
                ],
                ..Default::default()
            }),
            _ => Err(ProviderError::AccessDenied { status: None }),
        }
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        _: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        let (tx, rx) = oneshot::channel();
        self.suggestions.send((prefix.into(), tx)).unwrap();
        Ok(rx.await.unwrap())
    }
}

struct Media {
    previews: mpsc::UnboundedSender<Request<Vec<u8>>>,
    originals: mpsc::UnboundedSender<Request<Vec<u8>>>,
}
#[async_trait]
impl ThumbnailSource for Media {
    async fn fetch(&self, url: &str) -> Result<Vec<u8>, ThumbnailError> {
        let (tx, rx) = oneshot::channel();
        self.previews.send((url.into(), tx)).unwrap();
        Ok(rx.await.unwrap())
    }
}

struct Body(Option<Vec<u8>>);
#[async_trait]
impl OriginalBody for Body {
    async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, OriginalError> {
        Ok(self.0.take())
    }
}
#[async_trait]
impl OriginalSource for Media {
    async fn open(&self, url: &str) -> Result<Original, OriginalError> {
        let (tx, rx) = oneshot::channel();
        self.originals.send((url.into(), tx)).unwrap();
        Ok(Original {
            extension: None,
            body: Box::new(Body(Some(rx.await.unwrap()))),
        })
    }
}

struct Memory;
#[async_trait]
impl ThumbnailCache for Memory {
    async fn get(&self, _: &ThumbnailRequest) -> Result<Option<Vec<u8>>, ThumbnailCacheError> {
        Ok(None)
    }
    async fn put(&self, _: &ThumbnailRequest, _: Arc<[u8]>) -> Result<(), ThumbnailCacheError> {
        Ok(())
    }
}
#[async_trait]
impl DownloadStore for Memory {
    async fn save_original(
        &self,
        id: &PostId,
        original: Original,
    ) -> Result<SavedFile, DownloadError> {
        self.save_controlled(id, original, &DownloadControl::default())
            .await
    }
    async fn save_metadata(&self, _: &Post) -> Result<(), DownloadStoreError> {
        Ok(())
    }
}
#[async_trait]
impl QueueDownloadStore for Memory {
    async fn save_controlled(
        &self,
        id: &PostId,
        mut original: Original,
        control: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        let bytes = control.read(original.body.next_chunk()).await?.unwrap();
        control.begin_publication()?;
        Ok(SavedFile {
            published_metadata: None,
            path: format!("{}-{}", id.site, id.number).into(),
            bytes_written: bytes.len() as u64,
        })
    }
}

struct AlternateDestination;

#[async_trait]
impl DownloadStore for AlternateDestination {
    async fn save_original(
        &self,
        id: &PostId,
        original: Original,
    ) -> Result<SavedFile, DownloadError> {
        self.save_controlled(id, original, &DownloadControl::default())
            .await
    }

    async fn save_metadata(&self, post: &Post) -> Result<(), DownloadStoreError> {
        Memory.save_metadata(post).await
    }
}

#[async_trait]
impl QueueDownloadStore for AlternateDestination {
    async fn save_controlled(
        &self,
        id: &PostId,
        original: Original,
        control: &DownloadControl,
    ) -> Result<SavedFile, DownloadError> {
        let mut file = Memory.save_controlled(id, original, control).await?;
        file.path = std::path::Path::new("other-destination").join(file.path);
        Ok(file)
    }
}

struct Client {
    app: AppFacade,
    previews: mpsc::UnboundedReceiver<Request<Vec<u8>>>,
    originals: mpsc::UnboundedReceiver<Request<Vec<u8>>>,
}

fn client() -> Client {
    let (preview_tx, previews) = mpsc::unbounded_channel();
    let (original_tx, originals) = mpsc::unbounded_channel();
    let media = Arc::new(Media {
        previews: preview_tx,
        originals: original_tx,
    });
    Client {
        app: AppFacade::new(media.clone(), Arc::new(Memory), media, Arc::new(Memory)),
        previews,
        originals,
    }
}

fn page(number: u32) -> PageRequest {
    PageRequest {
        number: number.try_into().unwrap(),
        size: NonZeroU32::new(3).unwrap(),
    }
}

async fn requested<T>(
    requests: &mut mpsc::UnboundedReceiver<Request<T>>,
    expected: &str,
) -> oneshot::Sender<T> {
    let (actual, reply) = timeout(WAIT, requests.recv()).await.unwrap().unwrap();
    assert_eq!(actual, expected);
    reply
}

#[tokio::test(start_paused = true)]
async fn filtered_selection_preserves_page_boundaries_and_limits_media_io() {
    let Client {
        mut app,
        mut previews,
        mut originals,
    } = client();
    let (provider, _) = Catalog::new("one");
    let site = app.open_site(provider.clone());
    let mut query = SearchQuery::new(vec![]);
    let first = site.search(&query, page(1)).await.unwrap();
    assert!(first.posts.is_empty() && first.has_next);
    assert_eq!(first.skipped, [skipped()]);
    assert_eq!(*provider.searches.lock().unwrap(), [page(1)]);
    query.ratings = RatingSelection::Explicit(Default::default());
    assert!(site.search(&query, page(2)).await.unwrap().posts.is_empty());
    assert_eq!(*provider.searches.lock().unwrap(), [page(1)]);
    query.ratings = RatingSelection::Default;
    assert_eq!(
        site.search(&query, page(3)).await.unwrap_err(),
        ProviderError::AccessDenied { status: None }
    );
    let last = site.search(&query, page(2)).await.unwrap();
    assert!(!last.has_next && last.skipped.is_empty());
    assert_eq!(
        last.posts
            .iter()
            .map(|p| p.post().id.number)
            .collect::<Vec<_>>(),
        [9, 4]
    );
    let mut cards = site.thumbnails();
    site.set_visible(&last.posts[..1]);
    requested(&mut previews, "one/preview/9")
        .await
        .send(vec![5])
        .unwrap();
    timeout(
        WAIT,
        cards.wait_for(|v| matches!(v[0].state, ThumbnailState::Ready(_))),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(
        app.download(&last.posts[1]).await,
        Err(DownloadError::Unavailable(
            DownloadUnavailable::MissingOriginalUrl
        ))
    ));
    let (result, ()) = tokio::join!(app.download(&last.posts[0]), async {
        let finish = requested(&mut originals, "one/original/9").await;
        app.close_site();
        finish.send(vec![7, 8]).unwrap();
    });
    let saved = result.unwrap();
    assert_eq!(saved.id, last.posts[0].post().id);
    assert_eq!(saved.file.bytes_written, 2);
    assert!(previews.try_recv().is_err() && originals.try_recv().is_err());
    assert!(app.downloads().borrow().is_empty());
}

#[tokio::test(start_paused = true)]
async fn switching_site_retires_pending_views_and_retains_original_jobs() {
    let Client {
        mut app,
        mut previews,
        mut originals,
    } = client();
    let (first, mut old_tags) = Catalog::new("first");
    let (second, mut new_tags) = Catalog::new("second");
    let mut jobs = app.downloads();
    let q = SearchQuery::new(vec![]);
    let old = app.open_site(first);
    old.set_input("sky", None);
    let mut late_tags = requested(&mut old_tags, "sky").await;
    let page_one = old.search(&q, page(2)).await.unwrap();
    old.set_visible(&page_one.posts[..1]);
    let mut late_card = requested(&mut previews, "first/preview/9").await;
    let first_job = app.enqueue(&page_one.posts[0]);
    let finish_first = requested(&mut originals, "first/original/9").await;

    let new = app.open_site(second);
    timeout(WAIT, async {
        tokio::join!(late_tags.closed(), late_card.closed());
    })
    .await
    .unwrap();
    let mut suggestions = new.suggestions();
    assert_eq!(*suggestions.borrow(), AutocompleteState::Ready(Ok(vec![])));
    assert!(new.thumbnails().borrow().is_empty());
    new.set_input("sky", None);
    let reply = vec![TagSuggestion {
        category: None,
        name: Tag::new("skyline").unwrap(),
        post_count: None,
    }];
    requested(&mut new_tags, "sky")
        .await
        .send(reply.clone())
        .unwrap();
    timeout(
        WAIT,
        suggestions.wait_for(|s| s == &AutocompleteState::Ready(Ok(reply.clone()))),
    )
    .await
    .unwrap()
    .unwrap();
    let page_two = new.search(&q, page(2)).await.unwrap();
    let second_job = app.enqueue(&page_two.posts[0]);
    assert_ne!(first_job, second_job);
    let finish_second = requested(&mut originals, "second/original/9").await;
    app.close_site();
    assert!(app.site().is_none());
    finish_second.send(vec![2]).unwrap();
    finish_first.send(vec![1]).unwrap();
    let done = timeout(
        WAIT,
        jobs.wait_for(|v| {
            v.len() == 2
                && v.iter()
                    .all(|j| matches!(j.state, DownloadState::Succeeded))
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        (done[0].id, &done[0].post),
        (first_job, &page_one.posts[0].post().id)
    );
    assert_eq!(
        (done[1].id, &done[1].post),
        (second_job, &page_two.posts[0].post().id)
    );
    assert_ne!(done[0].saved_file, done[1].saved_file);
}

#[tokio::test(start_paused = true)]
async fn blacklist_gates_viewport_sample_and_new_downloads() {
    use booru_core::blacklist::*;
    let Client {
        mut app,
        mut previews,
        mut originals,
    } = client();
    let (provider, _) = Catalog::new("one");
    let rules = ActiveRules::new(
        provider.site.clone(),
        true,
        &[Rule {
            id: RuleId(1),
            scope: Scope::Global,
            enabled: true,
            except: Default::default(),
            expression: Expression::parse("-cat").unwrap().unwrap(),
        }],
    );
    let query = SearchQuery::new(vec![]);
    let site = app.open_site(provider.clone());
    let legacy = site.search(&query, page(2)).await.unwrap();
    provider.searches.lock().unwrap().clear();
    site.start_filtered(
        SearchQuery {
            ratings: RatingSelection::Explicit(Default::default()),
            ..query.clone()
        },
        rules.clone(),
        page(1).size,
        true,
    )
    .unwrap();
    let empty = site.request_filtered().unwrap().await;
    assert!(!site.finish_filtered(empty).unwrap().has_next);
    assert!(provider.searches.lock().unwrap().is_empty());
    site.start_filtered(query.clone(), rules.clone(), page(1).size, true)
        .unwrap();
    let first = site.request_filtered().unwrap().await;
    let summary = site.finish_filtered(first).unwrap();
    assert!(summary.has_next && summary.newly_visible == 0);
    assert_eq!(summary.skipped, [skipped()]);
    assert_eq!(*provider.searches.lock().unwrap(), [page(1)]);
    let second = site.request_filtered().unwrap().await;
    let summary = site.finish_filtered(second).unwrap();
    assert!(!summary.has_next && summary.newly_visible == 0);
    assert_eq!(site.filtered().unwrap().matched_count(), 2);
    assert_eq!(site.filtered().unwrap().visible().count(), 0);
    site.set_visible(&legacy.posts);
    assert!(site.thumbnails().borrow().is_empty());
    assert!(previews.try_recv().is_err());
    site.reveal_filtered(true);
    let shown = site.filtered().unwrap().visible().collect::<Vec<_>>();
    site.set_filtered_visible(&shown[..1]).unwrap();
    let mut preview = requested(&mut previews, "one/preview/9").await;
    let sample = app.filtered_sample(&shown[0]).unwrap().unwrap();
    let (sample_result, ()) = tokio::join!(sample, async {
        let mut sample = requested(&mut previews, "one/sample/9").await;
        app.site().unwrap().reveal_filtered(false);
        timeout(WAIT, preview.closed()).await.unwrap();
        timeout(WAIT, sample.closed()).await.unwrap();
    });
    assert!(sample_result.is_none());
    assert!(app.filtered_sample(&shown[0]).is_err());
    assert!(app.filtered_download(&shown[0]).is_err());
    assert!(app.filtered_enqueue(&shown[0]).is_err());
    assert!(app.site().unwrap().set_filtered_visible(&shown).is_err());
    assert!(originals.try_recv().is_err());
    assert!(
        app.site()
            .unwrap()
            .filtered()
            .unwrap()
            .hidden(&shown[0].post().id)
    );

    let site = app.site().unwrap();
    site.start_filtered(query.clone(), rules.clone(), page(1).size, true)
        .unwrap();
    site.reveal_filtered(true);
    let stale = site.request_filtered().unwrap();
    site.start_filtered(query, rules, page(1).size, true)
        .unwrap();
    let fresh = site.request_filtered().unwrap();
    assert!(site.finish_filtered(stale.await).is_err());
    assert!(!site.filtered().unwrap().temporary());
    assert!(site.finish_filtered(fresh.await).is_ok());
}

fn open_tab(app: &mut AppFacade, provider: Arc<dyn Provider>) -> booru_core::SessionId {
    let site = provider.site_id().clone();
    let id = app.create_session(site.clone(), SearchQuery::new(vec![]));
    app.activate_session(
        id,
        booru_core::AccountScope::Anonymous,
        booru_core::blacklist::ActiveRules::new(site, true, &[]),
        page(1).size,
        |_| Ok(provider),
    )
    .unwrap();
    id
}

#[tokio::test(start_paused = true)]
async fn tab_pages_and_permissions_are_local_and_jobs_outlive_tabs() {
    let Client {
        mut app,
        mut originals,
        ..
    } = client();
    let (searches, mut requests) = mpsc::unbounded_channel();
    let (suggestions, _) = mpsc::unbounded_channel();
    let (one, _) = Catalog::new("one");
    let (two, _) = Catalog::new("two");
    let one_provider = Arc::new(ControlledCatalog {
        site: one.site.clone(),
        searches: searches.clone(),
        suggestions: suggestions.clone(),
    });
    let two_provider = Arc::new(ControlledCatalog {
        site: two.site.clone(),
        searches,
        suggestions,
    });
    let draft = app.create_session(one.site.clone(), SearchQuery::new(vec![]));
    assert!(app.session(draft).is_none());
    assert_eq!(app.session_draft(draft).unwrap().site, one.site);
    assert!(requests.try_recv().is_err());

    let account = booru_core::AccountScope::Anonymous;
    let a = activate_tab(&mut app, one_provider.clone(), account);
    let b = activate_tab(&mut app, two_provider, account);
    let same_site = activate_tab(&mut app, one_provider, account);
    let ra = tokio::spawn(app.session(a).unwrap().request_filtered().unwrap());
    let reply_a = requested(&mut requests, "tab").await;
    let rb = tokio::spawn(app.session(b).unwrap().request_filtered().unwrap());
    let reply_b = requested(&mut requests, "tab").await;

    let answer = |reply: oneshot::Sender<Result<PostPage, ProviderError>>, site: &Catalog| {
        reply
            .send(Ok(PostPage {
                posts: vec![site.post(9, Rating::Safe, true)],
                ..Default::default()
            }))
            .unwrap();
    };
    answer(reply_b, &two);
    assert!(
        app.session(a)
            .unwrap()
            .finish_filtered(rb.await.unwrap())
            .is_err()
    );
    let rb = tokio::spawn(app.session(b).unwrap().request_filtered().unwrap());
    answer(requested(&mut requests, "tab").await, &two);
    app.session(b)
        .unwrap()
        .finish_filtered(rb.await.unwrap())
        .unwrap();
    answer(reply_a, &one);
    app.session(a)
        .unwrap()
        .finish_filtered(ra.await.unwrap())
        .unwrap();
    let rc = tokio::spawn(app.session(same_site).unwrap().request_filtered().unwrap());
    answer(requested(&mut requests, "tab").await, &one);
    app.session(same_site)
        .unwrap()
        .finish_filtered(rc.await.unwrap())
        .unwrap();

    let selection = |app: &mut AppFacade, id| {
        let session = app.session(id).unwrap();
        session.feed().visible().next().unwrap()
    };
    let sa = selection(&mut app, a);
    let sb = selection(&mut app, b);
    let sc = selection(&mut app, same_site);
    assert_eq!(sa.post().id.number, sb.post().id.number);
    assert_ne!(sa.post().id, sb.post().id);
    assert_eq!(sa.post().id, sc.post().id);
    assert!(app.session_enqueue(b, &sa).is_err());
    assert!(app.session_enqueue(same_site, &sa).is_err());

    let job_a = app.session_enqueue(a, &sa).unwrap();
    app.set_download_store(Arc::new(AlternateDestination));
    assert_eq!(app.session_enqueue(same_site, &sc).unwrap(), job_a);
    let job_b = app.session_enqueue(b, &sb).unwrap();
    assert_ne!(job_a, job_b);
    assert!(app.close_session(a));
    assert!(app.close_session(b));
    assert!(app.close_session(same_site));
    assert!(app.close_session(draft));
    assert!(app.session_enqueue(a, &sa).is_err());

    let mut replies = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let (url, reply) = timeout(WAIT, originals.recv()).await.unwrap().unwrap();
        replies.insert(url, reply);
    }
    for site in ["one", "two"] {
        replies
            .remove(&format!("{site}/original/9"))
            .unwrap()
            .send(vec![1])
            .unwrap();
    }
    let mut downloads = app.downloads();
    let jobs = timeout(
        WAIT,
        downloads.wait_for(|jobs| {
            jobs.iter()
                .all(|job| matches!(job.state, DownloadState::Succeeded))
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(jobs[0].id, job_a);
    assert_eq!(
        jobs[0].saved_file.as_ref().unwrap().path,
        std::path::Path::new("one-9")
    );
    assert_eq!(jobs[1].id, job_b);
    assert_eq!(
        jobs[1].saved_file.as_ref().unwrap().path,
        std::path::Path::new("other-destination/two-9")
    );
}

#[tokio::test(start_paused = true)]
async fn rating_reset_and_account_invalidation_retire_old_generations() {
    let Client { mut app, .. } = client();
    let (one, _) = Catalog::new("one");
    let (two, _) = Catalog::new("two");
    let a = open_tab(&mut app, one.clone());
    let b = open_tab(&mut app, one.clone());
    let other = open_tab(&mut app, two);
    let before = app.session(a).unwrap().generation();
    let other_generation = app.session(other).unwrap().generation();
    let stale = app.session(a).unwrap().request_filtered().unwrap();
    assert_eq!(
        app.set_site_ratings(&one.site, RatingSelection::Explicit(Default::default())),
        2
    );
    assert!(app.session(a).unwrap().generation() > before);
    assert_eq!(app.session(other).unwrap().generation(), other_generation);
    assert!(
        app.session(a)
            .unwrap()
            .finish_filtered(stale.await)
            .is_err()
    );
    let empty = app.session(a).unwrap().request_filtered().unwrap().await;
    assert!(
        !app.session(a)
            .unwrap()
            .finish_filtered(empty)
            .unwrap()
            .has_next
    );
    assert!(one.searches.lock().unwrap().is_empty());
    assert_eq!(
        app.invalidate_account(&one.site, booru_core::AccountScope::Anonymous),
        2
    );
    assert!(app.session(a).is_none());
    assert!(app.session(b).is_none());
    assert!(app.session(other).is_some());
    assert_eq!(app.session_draft(a).unwrap().site, one.site);
    let session = app
        .activate_session(
            a,
            booru_core::AccountScope::Authenticated(1),
            booru_core::blacklist::ActiveRules::new(one.site.clone(), true, &[]),
            page(1).size,
            |_| Ok(one),
        )
        .unwrap();
    assert!(session.generation() > before);
}

struct ControlledCatalog {
    site: SiteId,
    searches: mpsc::UnboundedSender<Request<Result<PostPage, ProviderError>>>,
    suggestions: mpsc::UnboundedSender<Request<Result<Vec<TagSuggestion>, ProviderError>>>,
}

#[async_trait]
impl Provider for ControlledCatalog {
    fn site_id(&self) -> &SiteId {
        &self.site
    }

    async fn search(&self, query: &SearchQuery, _: PageRequest) -> Result<PostPage, ProviderError> {
        let (reply, result) = oneshot::channel();
        self.searches
            .send((query.tags[0].as_str().to_owned(), reply))
            .unwrap();
        result.await.unwrap()
    }

    async fn suggest_tags(
        &self,
        prefix: &str,
        _: NonZeroU32,
    ) -> Result<Vec<TagSuggestion>, ProviderError> {
        let (reply, result) = oneshot::channel();
        self.suggestions.send((prefix.to_owned(), reply)).unwrap();
        result.await.unwrap()
    }
}

fn activate_tab(
    app: &mut AppFacade,
    provider: Arc<dyn Provider>,
    account: booru_core::AccountScope,
) -> booru_core::SessionId {
    let site = provider.site_id().clone();
    let draft = app.create_session(
        site.clone(),
        SearchQuery::new(vec![Tag::new("tab").unwrap()]),
    );
    app.activate_session(
        draft,
        account,
        booru_core::blacklist::ActiveRules::new(site, true, &[]),
        page(1).size,
        |_| Ok(provider),
    )
    .unwrap();
    draft
}

#[tokio::test(start_paused = true)]
async fn shared_cooldown_does_not_share_results_or_cross_accounts() {
    use booru_core::AccountScope::{Anonymous, Authenticated};
    let Client { mut app, .. } = client();
    let (searches, mut search_requests) = mpsc::unbounded_channel();
    let (suggestions, mut suggestion_requests) = mpsc::unbounded_channel();
    let provider = Arc::new(ControlledCatalog {
        site: SiteId::new("one").unwrap(),
        searches: searches.clone(),
        suggestions: suggestions.clone(),
    });
    let other_site = Arc::new(ControlledCatalog {
        site: SiteId::new("two").unwrap(),
        searches,
        suggestions,
    });
    let a = activate_tab(&mut app, provider.clone(), Anonymous);
    let b = activate_tab(&mut app, provider.clone(), Anonymous);
    let another_account = activate_tab(&mut app, provider, Authenticated(1));
    let another_site = activate_tab(&mut app, other_site, Anonymous);

    let session = app.session(a).unwrap();
    let mut updates = session.suggestions();
    session.set_input("cat", None);
    requested(&mut suggestion_requests, "cat")
        .await
        .send(Ok(vec![TagSuggestion {
            name: Tag::new("cat").unwrap(),
            category: None,
            post_count: Some(1),
        }]))
        .unwrap();
    updates
        .wait_for(
            |state| matches!(state, AutocompleteState::Ready(Ok(values)) if !values.is_empty()),
        )
        .await
        .unwrap();

    let page = app.session(a).unwrap().request_filtered().unwrap();
    let request = tokio::spawn(page);
    let delay = Duration::from_secs(8);
    requested(&mut search_requests, "tab")
        .await
        .send(Err(ProviderError::RateLimited {
            retry_after: Some(delay),
        }))
        .unwrap();
    assert!(
        app.session(a)
            .unwrap()
            .finish_filtered(request.await.unwrap())
            .is_err()
    );

    let session = app.session(b).unwrap();
    session.set_input("cat", None);
    assert!(matches!(
        &*session.suggestions().borrow(),
        AutocompleteState::Ready(Err(ProviderError::RateLimited { .. }))
    ));
    let blocked = session.request_filtered().unwrap().await;
    assert!(matches!(
        session.finish_filtered(blocked),
        Err(booru_core::FilteredSearchError::Provider(
            ProviderError::RateLimited { .. }
        ))
    ));
    assert!(search_requests.try_recv().is_err());
    assert!(suggestion_requests.try_recv().is_err());

    let session = app.session(a).unwrap();
    session.set_input("cat", None);
    assert!(
        matches!(&*session.suggestions().borrow(), AutocompleteState::Ready(Ok(values)) if values.len() == 1)
    );

    for id in [another_account, another_site] {
        let session = app.session(id).unwrap();
        let request = tokio::spawn(session.request_filtered().unwrap());
        requested(&mut search_requests, "tab")
            .await
            .send(Ok(PostPage::default()))
            .unwrap();
        session.finish_filtered(request.await.unwrap()).unwrap();
    }

    tokio::time::advance(delay).await;
    let session = app.session(b).unwrap();
    session.set_input("cat", None);
    requested(&mut suggestion_requests, "cat")
        .await
        .send(Err(ProviderError::Http {
            status: 503,
            retry_after: Some(delay),
        }))
        .unwrap();
    let mut suggestions = session.suggestions();
    suggestions
        .wait_for(|value| matches!(value, AutocompleteState::Ready(Err(_))))
        .await
        .unwrap();
    let session = app.session(a).unwrap();
    let blocked = session.request_filtered().unwrap().await;
    assert!(matches!(
        session.finish_filtered(blocked),
        Err(booru_core::FilteredSearchError::Provider(
            ProviderError::RateLimited { .. }
        ))
    ));
    assert!(search_requests.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn previews_share_four_slots_with_sample_and_queue_has_two_independent_slots() {
    let Client {
        mut app,
        mut previews,
        mut originals,
    } = client();
    let (searches, mut requests) = mpsc::unbounded_channel();
    let (suggestions, _) = mpsc::unbounded_channel();
    let provider = Arc::new(ControlledCatalog {
        site: SiteId::new("one").unwrap(),
        searches,
        suggestions,
    });
    let (posts, _) = Catalog::new("one");
    let a = activate_tab(
        &mut app,
        provider.clone(),
        booru_core::AccountScope::Anonymous,
    );
    let b = activate_tab(&mut app, provider, booru_core::AccountScope::Anonymous);
    for (id, numbers) in [(a, 1..4), (b, 4..7)] {
        let session = app.session(id).unwrap();
        let request = tokio::spawn(session.request_filtered().unwrap());
        requested(&mut requests, "tab")
            .await
            .send(Ok(PostPage {
                posts: numbers.map(|n| posts.post(n, Rating::Safe, true)).collect(),
                ..Default::default()
            }))
            .unwrap();
        session.finish_filtered(request.await.unwrap()).unwrap();
    }

    let a_posts: Vec<_> = app.session(a).unwrap().feed().visible().collect();
    let b_posts: Vec<_> = app.session(b).unwrap().feed().visible().collect();
    app.session(a)
        .unwrap()
        .set_focus(Some(&a_posts[0]))
        .unwrap();
    let sample = tokio::spawn(app.session_sample(a, &a_posts[0]).unwrap().unwrap());
    let mut sample_reply = requested(&mut previews, "one/sample/1").await;
    app.session(a)
        .unwrap()
        .set_filtered_visible(&a_posts)
        .unwrap();
    let mut a_replies = Vec::new();
    for number in 1..4 {
        a_replies.push(requested(&mut previews, &format!("one/preview/{number}")).await);
    }
    app.session(b)
        .unwrap()
        .set_filtered_visible(&b_posts)
        .unwrap();
    assert!(
        timeout(Duration::from_millis(10), previews.recv())
            .await
            .is_err()
    );

    let jobs: Vec<_> = [(a, &a_posts[0]), (b, &b_posts[0]), (b, &b_posts[2])]
        .into_iter()
        .map(|(tab, post)| app.session_enqueue(tab, post).unwrap())
        .collect();
    let mut queue = app.downloads();
    let mut original_replies = Vec::new();
    for _ in 0..2 {
        original_replies.push(timeout(WAIT, originals.recv()).await.unwrap().unwrap().1);
    }
    assert!(
        timeout(Duration::from_millis(10), originals.recv())
            .await
            .is_err()
    );
    assert_eq!(
        queue
            .borrow()
            .iter()
            .filter(|job| matches!(job.state, DownloadState::Running))
            .count(),
        2
    );

    let a_updates = app.session(a).unwrap().thumbnails();
    assert!(app.background_session(a));
    assert!(a_updates.borrow().is_empty());
    assert!(app.session_sample(a, &a_posts[0]).is_err());
    timeout(WAIT, sample_reply.closed()).await.unwrap();
    assert!(sample.await.unwrap().is_none());
    for reply in &mut a_replies {
        timeout(WAIT, reply.closed()).await.unwrap();
    }
    for number in 4..7 {
        requested(&mut previews, &format!("one/preview/{number}"))
            .await
            .send(vec![1])
            .unwrap();
    }

    assert!(app.close_session(b));
    original_replies.pop().unwrap().send(vec![1]).unwrap();
    requested(&mut originals, "one/original/6")
        .await
        .send(vec![1])
        .unwrap();
    original_replies.pop().unwrap().send(vec![1]).unwrap();
    timeout(
        WAIT,
        queue.wait_for(|all| {
            all.len() == jobs.len()
                && all
                    .iter()
                    .all(|job| matches!(job.state, DownloadState::Succeeded))
        }),
    )
    .await
    .unwrap()
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn hidden_selection_keeps_only_the_panel_identity_and_never_renews_a_permission() {
    use booru_core::blacklist::*;
    let Client {
        mut app,
        mut previews,
        ..
    } = client();
    let (one, _) = Catalog::new("one");
    let a = open_tab(&mut app, one.clone());
    let b = open_tab(&mut app, one.clone());
    let rule = Rule {
        id: RuleId(1),
        scope: Scope::Global,
        enabled: true,
        except: Default::default(),
        expression: Expression::parse("-cat").unwrap().unwrap(),
    };
    let session = app.session(a).unwrap();
    assert!(session.replace_filtered_rules(ActiveRules::new(one.site.clone(), true, &[rule])));
    session.reveal_filtered(true);
    for id in [a, b] {
        let session = app.session(id).unwrap();
        for _ in 0..2 {
            let response = session.request_filtered().unwrap().await;
            session.finish_filtered(response).unwrap();
        }
    }

    let session = app.session(a).unwrap();
    let selection = session.feed().visible().next().unwrap();
    let id = selection.post().id.clone();
    session.set_focus(Some(&selection)).unwrap();
    let sample = tokio::spawn(app.session_sample(a, &selection).unwrap().unwrap());
    let mut reply = requested(&mut previews, "one/sample/9").await;

    let session = app.session(a).unwrap();
    session.reveal_filtered(false);
    assert_eq!(session.selected_post(), Some(&id));
    assert!(session.feed().hidden(&id));
    timeout(WAIT, reply.closed()).await.unwrap();
    assert!(sample.await.unwrap().is_none());
    assert!(app.session_sample(a, &selection).is_err());
    assert!(app.session_download(a, &selection).is_err());
    assert!(app.session_enqueue(a, &selection).is_err());
    let other_selection = app.session(b).unwrap().feed().visible().next().unwrap();
    assert!(app.session_download(b, &other_selection).is_ok());

    let session = app.session(a).unwrap();
    session.reveal_filtered(true);
    let shown = session.feed().visible().next().unwrap();
    assert_eq!(shown.post().id, id);
    assert!(app.session_sample(a, &shown).is_err());
    assert!(app.session_enqueue(a, &selection).is_err());
    app.session(a).unwrap().set_focus(Some(&shown)).unwrap();
    let late = app.session_sample(a, &shown).unwrap().unwrap();
    let actual = tokio::spawn(late);
    let mut reply = requested(&mut previews, "one/sample/9").await;
    app.session(a).unwrap().set_focus(None).unwrap();
    timeout(WAIT, reply.closed()).await.unwrap();
    assert!(actual.await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn account_change_cancels_pending_search_and_input_of_only_its_tabs() {
    use booru_core::AccountScope;
    let Client { mut app, .. } = client();
    let (searches, mut search_requests) = mpsc::unbounded_channel();
    let (suggestions, mut suggestion_requests) = mpsc::unbounded_channel();
    let site = SiteId::new("one").unwrap();
    let provider = Arc::new(ControlledCatalog {
        site: site.clone(),
        searches,
        suggestions,
    });
    let a = activate_tab(&mut app, provider.clone(), AccountScope::Authenticated(1));
    let b = activate_tab(&mut app, provider.clone(), AccountScope::Authenticated(2));
    let session = app.session(a).unwrap();
    let a_search = tokio::spawn(session.request_filtered().unwrap());
    let mut a_reply = requested(&mut search_requests, "tab").await;
    let mut a_input = session.suggestions();
    session.set_input("old", None);
    let mut a_suggestion_reply = requested(&mut suggestion_requests, "old").await;

    let session = app.session(b).unwrap();
    let b_search = tokio::spawn(session.request_filtered().unwrap());
    let b_reply = requested(&mut search_requests, "tab").await;
    let mut b_input = session.suggestions();
    session.set_input("new", None);
    let b_suggestion_reply = requested(&mut suggestion_requests, "new").await;
    b_reply.send(Ok(PostPage::default())).unwrap();
    session.finish_filtered(b_search.await.unwrap()).unwrap();

    assert_eq!(
        app.invalidate_account(&site, AccountScope::Authenticated(1)),
        1
    );
    timeout(WAIT, a_reply.closed()).await.unwrap();
    timeout(WAIT, a_suggestion_reply.closed()).await.unwrap();
    assert!(
        matches!(&*a_input.borrow_and_update(), AutocompleteState::Ready(Ok(values)) if values.is_empty())
    );
    b_suggestion_reply
        .send(Ok(vec![TagSuggestion {
            name: Tag::new("new_result").unwrap(),
            category: None,
            post_count: None,
        }]))
        .unwrap();
    timeout(
        WAIT,
        b_input.wait_for(
            |state| matches!(state, AutocompleteState::Ready(Ok(values)) if values.len() == 1),
        ),
    )
    .await
    .unwrap()
    .unwrap();

    let active = app
        .activate_session(
            a,
            AccountScope::Authenticated(3),
            booru_core::blacklist::ActiveRules::new(site, true, &[]),
            page(1).size,
            |_| Ok(provider),
        )
        .unwrap();
    assert!(active.finish_filtered(a_search.await.unwrap()).is_err());
    assert!(active.feed().visible().next().is_none());
}

#[tokio::test(start_paused = true)]
async fn new_tab_search_inherits_current_rating_policy() {
    let Client { mut app, .. } = client();
    let (one, _) = Catalog::new("one");
    let a = open_tab(&mut app, one.clone());
    app.set_site_ratings(&one.site, RatingSelection::Explicit(Default::default()));
    let session = app.session(a).unwrap();
    session.start_search(vec![Tag::new("artist").unwrap()], true);
    let response = session.request_filtered().unwrap().await;
    assert!(!session.finish_filtered(response).unwrap().has_next);
    assert!(one.searches.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn resuming_a_tab_applies_current_rules_before_reusing_its_selection() {
    use booru_core::blacklist::*;
    let Client { mut app, .. } = client();
    let (provider, _) = Catalog::new("one");
    let a = open_tab(&mut app, provider.clone());
    let session = app.session(a).unwrap();
    for _ in 0..2 {
        let response = session.request_filtered().unwrap().await;
        session.finish_filtered(response).unwrap();
    }
    let previous = session.feed().visible().next().unwrap();
    session.set_focus(Some(&previous)).unwrap();
    assert!(app.background_session(a));
    let rules = ActiveRules::new(
        provider.site.clone(),
        true,
        &[Rule {
            id: RuleId(1),
            scope: Scope::Global,
            enabled: true,
            except: Default::default(),
            expression: Expression::parse("-cat").unwrap().unwrap(),
        }],
    );
    let session = app
        .activate_session(
            a,
            booru_core::AccountScope::Anonymous,
            rules,
            page(1).size,
            |_| panic!("a resumed tab already has a provider"),
        )
        .unwrap();
    assert_eq!(session.selected_post(), Some(&previous.post().id));
    assert!(session.feed().hidden(&previous.post().id));
    assert!(app.session_sample(a, &previous).is_err());
    assert!(app.session_enqueue(a, &previous).is_err());
}

#[tokio::test(start_paused = true)]
async fn starting_a_search_retires_debounced_and_inflight_suggestions() {
    let Client { mut app, .. } = client();
    let (searches, _) = mpsc::unbounded_channel();
    let (suggestions, mut requests) = mpsc::unbounded_channel();
    let provider = Arc::new(ControlledCatalog {
        site: SiteId::new("one").unwrap(),
        searches,
        suggestions,
    });
    let tab = activate_tab(&mut app, provider, booru_core::AccountScope::Anonymous);
    let session = app.session(tab).unwrap();
    let mut updates = session.suggestions();
    session.set_input("old", None);
    session.start_search(vec![Tag::new("first").unwrap()], true);
    assert!(
        timeout(Duration::from_millis(300), requests.recv())
            .await
            .is_err()
    );
    assert!(
        matches!(&*updates.borrow_and_update(), AutocompleteState::Ready(Ok(values)) if values.is_empty())
    );

    session.set_input("same", None);
    let mut old = requested(&mut requests, "same").await;
    session.start_search(vec![Tag::new("second").unwrap()], true);
    timeout(WAIT, old.closed()).await.unwrap();
    session.set_input("same", None);
    requested(&mut requests, "same")
        .await
        .send(Ok(vec![TagSuggestion {
            name: Tag::new("same_fresh").unwrap(),
            category: None,
            post_count: None,
        }]))
        .unwrap();
    timeout(WAIT, updates.wait_for(|state| matches!(state, AutocompleteState::Ready(Ok(values)) if values.first().is_some_and(|value| value.name.as_str() == "same_fresh")))).await.unwrap().unwrap();
}

#[tokio::test]
async fn duplicate_has_independent_permissions_view_and_privacy() {
    use booru_core::{AccountScope, Privacy, TabPhase, blacklist::ActiveRules};
    let mut app = client().app;
    let (one, _) = Catalog::new("one");
    let site = one.site.clone();
    let a = app.create_private_session(site.clone(), SearchQuery::new(vec![]));
    let child = app.child_session(a, vec![]).unwrap();
    assert_eq!(app.tab_phase(child), Some(TabPhase::Draft));
    assert_eq!(app.privacy(child), Some(Privacy::Private));
    let normal = app.create_session(site.clone(), SearchQuery::new(vec![]));
    assert_eq!(app.privacy(normal), Some(Privacy::Normal));
    let s = app
        .activate_session(
            a,
            AccountScope::Anonymous,
            ActiveRules::new(site.clone(), true, &[]),
            page(1).size,
            |_| Ok(one.clone()),
        )
        .unwrap();
    for _ in 0..2 {
        let p = s.request_filtered().unwrap().await;
        s.finish_filtered(p).unwrap();
    }
    let old = s.feed().visible().next().unwrap();
    s.set_focus(Some(&old)).unwrap();
    s.view.offset = 37;
    s.view.panel_open = true;
    let b = app.duplicate_session(a).unwrap();
    assert_eq!(app.privacy(b), Some(Privacy::Private));
    app.background_session(a);
    assert_eq!(app.tab_phase(a), Some(TabPhase::Background));
    let s = app
        .activate_session(
            b,
            AccountScope::Anonymous,
            ActiveRules::new(site, true, &[]),
            page(1).size,
            |_| Ok(one),
        )
        .unwrap();
    assert_eq!(s.selected_post(), Some(&old.post().id));
    assert!(s.view.panel_open);
    assert_eq!(s.view.offset, 37);
    assert!(s.feed().resolve(&old).is_none());
    s.view.pinned = true;
    s.view.layout = 2;
    s.start_search(vec![], true);
    assert!(s.view.pinned && s.view.panel_open);
    assert_eq!(s.view.layout, 2);
    assert_eq!(s.view.offset, 0);
    assert!(app.session(a).unwrap().feed().resolve(&old).is_some());
    assert_eq!(app.tab_phase(b), Some(TabPhase::Active));
    app.close_session(b);
    assert_eq!(app.tab_phase(b), None);
}

#[tokio::test(start_paused = true)]
async fn oldest_background_tab_first_under_pressure_or_idle() {
    use booru_core::UnloadPolicy;
    let mut app = client().app;
    let (one, _) = Catalog::new("one");
    let a = open_tab(&mut app, one.clone());
    let b = open_tab(&mut app, one.clone());
    let _active = open_tab(&mut app, one);
    let mut p = UnloadPolicy::default();
    app.background_session(b);
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    app.background_session(a);
    assert_eq!(app.unload_candidate(p, 500), None);
    p.memory_bytes = Some(100);
    assert_eq!(app.unload_candidate(p, 500), Some(b));
    app.unload_session(b, |f| Ok::<_, ()>(Arc::new(f.clone())))
        .unwrap();
    assert_eq!(app.unload_candidate(p, 50), None);
    tokio::time::advance(std::time::Duration::from_secs(900)).await;
    assert_eq!(app.unload_candidate(p, 50), Some(a));
    app.close_session(a);
    assert_eq!(app.unload_candidate(p, 500), None);
}
