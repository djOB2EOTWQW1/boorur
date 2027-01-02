#[path = "bookmarks.rs"]
pub(super) mod bookmarks;
#[path = "local_media.rs"]
mod local_media;
#[path = "preferences.rs"]
pub(super) mod preferences;
#[path = "rules.rs"]
pub(super) mod rules;
#[path = "tabs.rs"]
mod tabs;
#[cfg(target_os = "linux")]
#[path = "viewer.rs"]
pub(super) mod viewer;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{
    dto::{self, Command, Error, Event, Reply, Result},
    open::Page,
    preview::{MAX_VISIBLE, Registry},
};
#[cfg(not(feature = "bridge-offline"))]
use booru_api::{
    danbooru::DanbooruProvider, download::HttpOriginalSource, thumbnails::HttpThumbnailSource,
    yandere::YandereProvider,
};
use booru_core::{
    AccountScope, AppFacade, BatchEnqueue, CancelResult, DownloadJob, FilteredPage,
    FilteredSearchError, JobId, PageRequest, PostId, Provider, Rating, RatingSelection,
    SearchQuery, SessionId, TabSession, Tag, visibility::VisiblePost,
};
use booru_storage::{AppPaths, PreferenceStore, RuleStore};
#[cfg(not(feature = "bridge-offline"))]
use booru_storage::{DiskDownloadStore, open_profile};
use tauri::ipc::Channel;
use tokio::{sync::watch, task::JoinHandle};

pub type Previews = Arc<Mutex<Registry>>;

#[cfg(not(feature = "bridge-offline"))]
pub fn online(previews: Previews) -> Result<Session> {
    let defaults = AppPaths::discover().map_err(|_| Error::Unavailable)?;
    let paths = open_profile(&defaults).map_err(|_| Error::Unavailable)?;
    from_paths(previews, &paths)
}

#[cfg(not(feature = "bridge-offline"))]
pub(super) fn from_paths(previews: Previews, paths: &AppPaths) -> Result<Session> {
    let (cache, preferences) = storage::cache(paths)?;
    let store = Arc::new(DiskDownloadStore::from_paths(paths));
    let facade = AppFacade::new(
        Arc::new(HttpThumbnailSource::new().map_err(|_| Error::Unavailable)?),
        Arc::new(cache.clone()),
        Arc::new(HttpOriginalSource::new().map_err(|_| Error::Unavailable)?),
        store,
    );
    Session::new(
        facade,
        (cache, preferences),
        paths,
        None,
        previews,
        |site| match site {
            booru_api::gelbooru::SITE => {
                let credentials =
                    booru_storage::SiteCredentials::load(&booru_core::SiteId::new(site).unwrap())?;
                Ok(Arc::new(booru_api::gelbooru::GelbooruProvider::new(
                    &credentials.account,
                    &credentials.api_key,
                )?))
            }
            "danbooru" => Ok(Arc::new(DanbooruProvider::new()?)),
            "yande.re" => Ok(Arc::new(YandereProvider::new()?)),
            _ => Err(Error::UnknownSite),
        },
    )
}

// Replacing a subscription closes its old channel producer, including on reload.
struct Subscription(JoinHandle<()>);
impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn subscribe<T: Send + Sync + Clone + 'static>(
    mut rx: watch::Receiver<T>,
    channel: Channel<Event>,
    mut map: impl FnMut(T) -> Option<Event> + Send + 'static,
) -> Subscription {
    Subscription(tokio::spawn(async move {
        loop {
            let snapshot = rx.borrow_and_update().clone();
            let Some(event) = map(snapshot) else { break };
            let queue = matches!(event, Event::Queue { .. });
            if channel.send(event).is_err() {
                break;
            }
            // Coalesce per-chunk updates. The final state is retained by watch.
            if queue {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if rx.changed().await.is_err() {
                break;
            }
        }
    }))
}

#[derive(Default)]
struct Tab {
    filter: u64,
    carry: Option<bool>,
    auto: bool,
    site: Option<booru_core::SiteId>,
    id: Option<SessionId>,
    source: Option<Arc<dyn Provider>>,
    private: bool,
    size: Option<std::num::NonZeroU32>,
    defaults: bool,
    ratings: RatingSelection,
    context: u64,
    feed_revision: u32,
    search_revision: u32,
    next: Option<u32>,
    pending: Option<u32>,
    seen: HashSet<PostId>,
    selected: HashMap<String, VisiblePost>,
    focus: Option<String>,
    sample: Option<Subscription>,
    focus_revision: u32,
    suggestions: Option<Subscription>,
    thumbnails: Option<Subscription>,
}

fn supported(site: &str) -> &'static [Rating] {
    use Rating::*;
    if site == "yande.re" {
        &[Safe, Questionable, Explicit]
    } else {
        &[General, Sensitive, Questionable, Explicit]
    }
}

#[path = "storage.rs"]
pub(super) mod storage;
pub struct Session {
    report: Option<(String, String, std::sync::Arc<str>)>,
    cache: booru_storage::DiskThumbnailCache,
    library_revision: u64,
    media_choices: local_media::Choices,
    bookmark_inspection: bookmarks::Inspection,
    bookmark_commit: Option<Arc<Mutex<bool>>>,
    layout: tabs::Layout,
    tab: Tab,
    active: u64,
    parked: HashMap<String, Tab>,
    snapshots: booru_storage::SessionState,
    #[cfg(target_os = "linux")]
    native: Option<viewer::Owner>,
    windows: super::windows::Windows,
    epoch: u64,
    preferences: preferences::Access,
    paths: AppPaths,
    history: preferences::HistoryState,
    preference_folders: HashMap<String, (String, PathBuf)>,
    preference_folder_serial: u64,
    offline_folder: Option<PathBuf>,
    rules: RuleStore,
    rule_revision: u64,
    locate_rule: Option<String>,
    account: u64,
    facade: AppFacade,
    pub(super) provider: fn(&str) -> Result<Arc<dyn Provider>>,
    quitting: bool,
    confirming: bool,
    client: u64,
    previews: Previews,
    events: Option<Channel<Event>>,
    queue: Option<Subscription>,
    jobs: watch::Receiver<Vec<DownloadJob>>,
    // The session owns cleanup, independently of any tasks that still hold media adapters.
    #[cfg(any(test, feature = "bridge-offline"))]
    pub(super) offline_root: Option<tempfile::TempDir>,
}

impl Session {
    pub fn new(
        facade: AppFacade,
        stores: (booru_storage::DiskThumbnailCache, PreferenceStore),
        paths: &AppPaths,
        offline_folder: Option<PathBuf>,
        previews: Previews,
        provider: fn(&str) -> Result<Arc<dyn Provider>>,
    ) -> Result<Self> {
        let jobs = facade.downloads();
        let (cache, preferences) = stores;
        preferences::site_id(preferences.snapshot().preferences.default_site.as_str())?;
        let ratings = booru_storage::AppConfig::load(paths)
            .map_err(|_| Error::Unavailable)?
            .ratings;
        let mut session = Self {
            report: None,
            cache,
            library_revision: 0,
            media_choices: Default::default(),
            bookmark_inspection: bookmarks::Inspection::default(),
            bookmark_commit: None,
            active: 0,
            layout: Default::default(),
            parked: HashMap::new(),
            snapshots: booru_storage::SessionState::new(paths),
            #[cfg(target_os = "linux")]
            native: None,
            windows: Default::default(),
            tab: Tab {
                ratings,
                ..Default::default()
            },
            epoch: 0,
            account: 1,
            preferences: preferences::Access::new(preferences),
            paths: paths.clone(),
            history: Default::default(),
            preference_folders: Default::default(),
            preference_folder_serial: 0,
            offline_folder,
            rule_revision: 0,
            locate_rule: None,
            rules: RuleStore::open(paths).map_err(|_| Error::Unavailable)?,
            facade,
            provider,
            quitting: false,
            confirming: false,
            client: 0,
            previews,
            events: None,
            queue: None,

            jobs,
            #[cfg(any(test, feature = "bridge-offline"))]
            offline_root: None,
        };
        session.layout.order.push("0".into());
        session.open_history_on_start(paths);
        crate::diagnostics::note(crate::diagnostics::Activity::Startup);
        Ok(session)
    }

    pub fn connect(&mut self, events: Channel<Event>) -> String {
        self.invalidate_library();
        self.retire();
        if let Some(old) = self.events.take() {
            let _ = old.send(Event::Disconnected);
        }
        self.preference_folders.remove(&self.client.to_string());
        self.client += 1;
        self.confirming = false;
        let mut failures = HashMap::new();
        self.queue = Some(subscribe(self.jobs.clone(), events.clone(), move |jobs| {
            for job in &jobs {
                if let booru_core::DownloadState::Failed(error) = &job.state {
                    if failures.insert(job.id, job.failed_at) != Some(job.failed_at) {
                        crate::diagnostics::record(error.diagnostic());
                    }
                } else {
                    failures.remove(&job.id);
                }
            }
            Some(Event::Queue {
                jobs: dto::jobs(&jobs),
            })
        }));
        self.events = Some(events);
        self.client.to_string()
    }

    pub fn check_client(&self, client: &str) -> Result<()> {
        if self.events.is_some() && self.scope() == client {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }

    pub fn generation(&self) -> u64 {
        self.tab.context
    }
    pub fn scope(&self) -> String {
        format!("{}:{}", self.client, self.generation())
    }
    pub fn attach(&mut self, label: &str, events: Channel<Event>) -> Result<String> {
        if label == "main" {
            Ok(self.connect(events))
        } else {
            if let Some(owner) = self.windows.owner(label) {
                self.preference_folders.remove(owner);
            }
            self.windows.attach(label, events)
        }
    }
    pub fn detach(&mut self, label: &str) {
        if let Some(owner) = self.windows.owner(label) {
            self.preference_folders.remove(owner);
        }
        self.windows.detach(label)
    }
    pub fn aux(&mut self, label: &str, client: &str, cmd: Command) -> Result<Reply> {
        self.windows.check(label, client)?;
        match (label, cmd) {
            (_, Command::Disconnect) => {
                self.detach(label);
                Ok(Reply::Done)
            }
            ("viewer", Command::View) => {
                let (grant, key) = self.windows.view()?;
                let post = self.tab.selected.get(key).ok_or(Error::Stale)?;
                Ok(Reply::View {
                    grant: grant.clone(),
                    post: (&post.post().id).into(),
                })
            }
            ("settings", Command::Rules) => self.document(),
            ("settings", Command::RuleTarget) => Ok(Reply::Target {
                id: self.locate_rule.take(),
            }),
            ("settings", Command::EditRules { revision, edit }) => self.edit_rules(&revision, edit),
            ("settings", Command::TemplatePreview { folders, filename }) => {
                self.template_preview(folders, filename)
            }
            ("settings", Command::Preferences) => self.preferences_reply(),
            ("settings", Command::EditPreferences { revision, edit }) => {
                self.preference_edit(client, false, &revision, edit)
            }
            ("settings", Command::ClearHistory) => self.clear_history(),
            ("settings", Command::SwitchSite { site }) => self.request_site_change(&site),
            ("settings", Command::Policy { site }) => self.policy(&site, None),
            (
                "settings",
                Command::ChangePolicy {
                    site,
                    revision,
                    ratings,
                },
            ) => self.policy(&site, Some((revision, ratings))),
            _ => Err(Error::AccessDenied),
        }
    }
    fn policy(&mut self, name: &str, edit: Option<(String, dto::Ratings)>) -> Result<Reply> {
        if !matches!(name, "danbooru" | "gelbooru" | "yande.re") {
            return Err(Error::UnknownSite);
        }
        let site = booru_core::SiteId::new(name).map_err(|_| Error::UnknownSite)?;
        let snapshot = if let Some((revision, ratings)) = edit {
            let expected = self.preferences.snapshot().revision;
            if revision != expected.to_string() {
                return Err(Error::Stale);
            }
            let selected = match RatingSelection::try_from(ratings)? {
                RatingSelection::Default => None,
                RatingSelection::Explicit(set) => Some(set),
            };
            let before = self.preferences.snapshot();
            let snapshot = match self
                .preferences
                .apply(expected, |p| p.set_ratings(&site, selected))
            {
                Ok(snapshot) => snapshot,
                Err(booru_storage::PreferenceError::Conflict) => {
                    self.reload_preferences(&before)?;
                    return Err(Error::Stale);
                }
                Err(_) => return Err(Error::Unavailable),
            };
            let ratings = snapshot.ratings(&site, supported(name));
            self.apply_ratings(&site, ratings, snapshot.uses_default_ratings(&site), true);
            self.broadcast_preferences();
            snapshot
        } else {
            self.preferences.snapshot()
        };
        Ok(Reply::Policy {
            ratings: (&snapshot.ratings(&site, supported(name))).into(),
            revision: snapshot.revision.to_string(),
        })
    }
    fn apply_ratings(
        &mut self,
        site: &booru_core::SiteId,
        ratings: RatingSelection,
        defaults: bool,
        notify: bool,
    ) {
        self.invalidate_library();
        let matches = |tab: &Tab| tab.source.as_ref().is_some_and(|p| p.site_id() == site);
        let active = matches(&self.tab);
        if active {
            self.retire();
        }
        self.facade.set_site_ratings(site, ratings.clone());
        for tab in self
            .parked
            .values_mut()
            .chain(std::iter::once(&mut self.tab))
            .filter(|tab| matches(tab))
        {
            if tab.ratings != ratings {
                tab.next = None;
                tab.filter += 1;
            }
            tab.defaults = defaults;
            tab.ratings = ratings.clone();
        }
        if active && notify {
            self.notify_reset(true);
        }
    }
    fn notify_reset(&self, refresh: bool) {
        if let Some(channel) = &self.events {
            let _ = channel.send(Event::Invalidated {
                context: self.tab.context.to_string(),
                ratings: self.display_ratings(),
                refresh,
            });
        }
    }
    pub fn account_changed(&mut self) -> Reply {
        let site = booru_core::SiteId::new("gelbooru").unwrap();
        self.facade
            .invalidate_account(&site, AccountScope::Authenticated(self.account));
        self.account += 1;
        self.clear_bookmark_live(&site);
        let matches = |tab: &Tab| tab.source.as_ref().is_some_and(|p| p.site_id() == &site);
        for tab in self.parked.values_mut().filter(|t| matches(t)) {
            // invalidate_account has already detached the provider and retained the query.
            *tab = Tab {
                id: tab.id,
                ratings: tab.ratings.clone(),
                defaults: tab.defaults,
                site: tab.site.clone(),
                private: tab.private,
                ..Default::default()
            };
        }
        if matches(&self.tab) {
            self.retire();
            self.tab.source = None;
            self.tab.size = None;
            self.tab.next = None;
            self.tab.site = Some(site);
            self.notify_reset(false);
        }
        if let Some(main) = &self.events {
            let _ = main.send(Event::AccountSaved);
        }
        self.context()
    }

    pub fn check_settings(&mut self, client: &str) -> Result<()> {
        self.windows.check("settings", client)
    }

    pub fn new_preference_folder(&mut self, owner: &str, choice: Option<PathBuf>) -> Result<Reply> {
        self.select_preference_folder(owner, choice)
    }

    fn switch(&mut self, key: u64, tab: Tab) -> Result<Reply> {
        self.ensure_id()?;
        if !self.tab.private {
            self.layout.last = Some(self.active.to_string());
        }
        self.retire();
        if let Some(id) = self.tab.id {
            self.facade.background_session(id);
        }
        let old = std::mem::replace(&mut self.tab, tab);
        self.parked.insert(self.active.to_string(), old);
        self.active = key;
        self.tab.context = self.epoch;
        if let Some(size) = self.tab.size {
            self.activate(size)?;
            self.cursor();
        }
        self.broadcast_preferences();
        let reply = self.resume();
        self.tab.auto = false;
        Ok(reply)
    }
    fn id(&self) -> Result<SessionId> {
        self.tab.id.ok_or(Error::SiteRequired)
    }
    fn site(&mut self) -> Result<&mut TabSession> {
        self.facade.session(self.id()?).ok_or(Error::SiteRequired)
    }
    fn activate(&mut self, size: std::num::NonZeroU32) -> Result<()> {
        let provider = self.tab.source.clone().ok_or(Error::SiteRequired)?;
        let site = provider.site_id().clone();
        if self.tab.size != Some(size) {
            if let Some(id) = self.tab.id.take() {
                self.facade.close_session(id);
            }
            let query = SearchQuery {
                tags: vec![],
                ratings: self.tab.ratings.clone(),
            };
            self.tab.id = Some(if self.tab.private {
                self.facade.create_private_session(site.clone(), query)
            } else {
                self.facade.create_session(site.clone(), query)
            });
            self.tab.size = Some(size);
        }
        let account = if site.as_str() == "gelbooru" {
            AccountScope::Authenticated(self.account)
        } else {
            AccountScope::Anonymous
        };
        self.facade
            .activate_session(
                self.id()?,
                account,
                self.rules.current().active(&site),
                size,
                move |_| Ok(provider),
            )
            .map_err(|_| Error::Unavailable)?;
        Ok(())
    }
    fn release(&mut self) {
        #[cfg(target_os = "linux")]
        self.end_view();
        self.revoke_bookmark_commit();
        self.windows.revoke();
        self.tab.focus = None;
        self.tab.sample = None;
        self.tab.thumbnails = None;
        self.tab.suggestions = None;
        self.previews.lock().unwrap().replace(std::iter::empty());
        if let Ok(site) = self.site() {
            let _ = site.set_filtered_visible(&[]);
            site.set_input("", None);
        }
    }
    fn retire(&mut self) {
        self.previews.lock().unwrap().clear_local();
        if let Ok(site) = self.site() {
            site.cancel_page();
        }
        self.release();
        self.epoch += 1;
        self.tab.context = self.epoch;
        self.tab.pending = None;
        self.tab.selected.clear();
        self.tab.seen.clear();
    }
    fn reset(&mut self) {
        self.retire();
        if let Some(id) = self.tab.id.take() {
            self.facade.close_session(id);
        }
        self.tab = Tab {
            private: self.tab.private,
            context: self.epoch,
            ratings: self.tab.ratings.clone(),
            ..Default::default()
        };
    }
    fn display_ratings(&self) -> dto::Ratings {
        if self.tab.defaults {
            (&RatingSelection::Default).into()
        } else {
            (&self.tab.ratings).into()
        }
    }
    fn context(&self) -> Reply {
        Reply::Context {
            context: self.tab.context.to_string(),
            ratings: self.display_ratings(),
        }
    }
    fn collect_posts(&mut self) -> Vec<dto::Post> {
        let token = self.token();
        let mut posts = Vec::new();
        if let Some(site) = self.tab.id.and_then(|id| self.facade.session(id)) {
            for post in site.feed().visible() {
                if self.tab.seen.insert(post.post().id.clone()) {
                    let key = format!("{token}-{}", self.tab.seen.len());
                    let mut item = dto::Post::new(key.clone(), &post);
                    item.returned = site.feed().reasons(&post).is_some();
                    posts.push(item);
                    self.tab.selected.insert(key, post);
                }
            }
        }
        posts
    }
    // Unlike the permission token, this identity survives tab switches, but
    // changes when the feed or its filters have been replaced.
    fn selection_scope(&self) -> String {
        format!(
            "{}-{}-{}",
            self.tab.feed_revision, self.tab.filter, self.rule_revision
        )
    }

    fn resume(&mut self) -> Reply {
        #[cfg(target_os = "linux")]
        self.end_view();
        self.revoke_bookmark_commit();
        self.tab.selected.clear();
        let hidden_selection = self
            .site()
            .is_ok_and(|s| s.selected_post().is_some_and(|p| s.feed().hidden(p)));
        if hidden_selection {
            self.release();
        }
        self.tab.seen.clear();
        let mut tabs: Vec<_> = self.parked.keys().cloned().collect();
        tabs.push(self.active.to_string());
        tabs.sort();
        let (view, selected) = self
            .site()
            .map(|s| (s.view.clone(), s.selected_post().cloned()))
            .unwrap_or_default();
        Reply::Resumed {
            display: (&view).into(),
            hidden_selection,
            token: self.token(),
            selection_scope: self.selection_scope(),
            shown: self.site().is_ok_and(|s| s.feed().temporary()),
            hidden: self.site().map_or(0, |s| s.feed().matched_count()),
            entries: self.entries(),
            anchor: view
                .anchor
                .filter(|id| self.site().is_ok_and(|s| !s.feed().hidden(id)))
                .map(|p| p.number.to_string()),
            offset: view.offset,
            width: view.panel_width,
            selected: selected
                .filter(|_| !hidden_selection)
                .map(|p| p.number.to_string()),
            opened: self.tab.source.is_some(),
            tab: self.active.to_string(),
            tabs,
            private: self.tab.private,
            posts: self.collect_posts(),
            context: self.tab.context.to_string(),
            ratings: self.display_ratings(),
            after: self.tab.next,
            revision: self.tab.search_revision,
        }
    }
    pub fn search(
        &mut self,
        context: &str,
        revision: u32,
        tags: Vec<String>,
        page: PageRequest,
    ) -> Result<impl Future<Output = Result<FilteredPage>> + Send + use<>> {
        self.id()?;
        if self.tab.context.to_string() != context || revision <= self.tab.search_revision {
            return Err(Error::Stale);
        }
        if page.number.get() != 1 {
            return Err(Error::InvalidArguments);
        }
        let tags = tags
            .iter()
            .map(|s| Tag::new(s))
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::InvalidArguments)?;
        self.release();
        self.tab.selected.clear();
        self.tab.seen.clear();
        self.tab.next = None;
        self.tab.feed_revision = revision;
        self.activate(page.size)?;
        let reset = self.preferences.snapshot().preferences.reset_search;
        let carry = self.tab.carry.take();
        self.site()?.start_search(tags, reset);
        if let Some(shown) = carry {
            self.site()?.reveal_filtered(shown);
        }
        self.windows.send_settings(Event::RuleCounts);
        self.request(revision)
    }

    pub fn record_confirmed_search(&mut self) {
        self.record_search();
    }

    fn request(
        &mut self,
        revision: u32,
    ) -> Result<impl Future<Output = Result<FilteredPage>> + Send + use<>> {
        let request = self.site()?.request_filtered().ok_or(Error::Stale)?;
        self.tab.search_revision = revision;
        self.tab.pending = Some(revision);
        Ok(async move { Ok(request.await) })
    }
    pub fn load_more(
        &mut self,
        context: &str,
        revision: u32,
        after: u32,
    ) -> Result<impl Future<Output = Result<FilteredPage>> + Send + use<>> {
        if self.tab.context.to_string() != context
            || revision <= self.tab.search_revision
            || self.tab.pending.is_some()
            || self.tab.next != Some(after)
        {
            return Err(Error::Stale);
        }
        self.request(revision)
    }
    pub fn finish(
        &mut self,
        context: &str,
        revision: u32,
        result: Result<FilteredPage>,
    ) -> Result<Reply> {
        if self.tab.context.to_string() != context || self.tab.pending != Some(revision) {
            return Err(Error::Stale);
        }
        self.tab.pending = None;
        let page = self.site()?.finish_filtered(result?).map_err(|e| match e {
            FilteredSearchError::Provider(e) => Error::from(e),
            _ => Error::Stale,
        })?;
        let source = match self.tab.site.as_ref().map(booru_core::SiteId::as_str) {
            Some("gelbooru") => "gelbooru",
            Some("danbooru") => "danbooru",
            Some("yande.re") => "yande.re",
            _ => "provider",
        };
        crate::diagnostics::search_page(source, page.newly_visible, page.skipped.len());
        self.tab.next = page.has_next.then_some(revision);
        self.windows.send_settings(Event::RuleCounts);
        Ok(Reply::Page {
            token: self.token(),
            selection_scope: self.selection_scope(),
            shown: self.site().is_ok_and(|s| s.feed().temporary()),
            hidden: self.site()?.feed().matched_count(),
            posts: self.collect_posts(),
            skipped: page.skipped.into_iter().map(Into::into).collect(),
            has_next: page.has_next,
        })
    }

    fn refresh_panel_preview(&mut self) {
        let version = self.previews.lock().unwrap().reset_panel();
        self.start_panel_preview(version, true);
    }

    fn start_panel_preview(&mut self, version: u64, refresh: bool) {
        self.tab.sample = None;
        let (Some(selection), Some(events), Some(id)) =
            (self.tab.focus.clone(), self.events.clone(), self.tab.id)
        else {
            return;
        };
        let quality = self
            .preferences
            .snapshot()
            .preferences
            .panel_preview_quality;
        let context = self.tab.context.to_string();
        let revision = self.tab.focus_revision;
        let update = move |uri, pending| {
            events.send(Event::Sample {
                context: context.clone(),
                revision,
                selection: selection.clone(),
                uri,
                pending,
            })
        };
        let Some(requests) = self
            .tab
            .focus
            .as_ref()
            .and_then(|focus| self.tab.selected.get(focus))
            .and_then(|post| self.facade.session_panel_previews(id, post, quality).ok())
        else {
            let _ = update(None, false);
            return;
        };
        let mut requests = requests.peekable();
        if requests.peek().is_none() {
            let _ = update(None, false);
            return;
        }
        if refresh {
            let _ = update(None, true);
        }
        let previews = self.previews.clone();
        self.tab.sample = Some(Subscription(tokio::spawn(async move {
            for (step, request) in requests {
                let bytes = match request.await {
                    Some(Ok(bytes)) => bytes,
                    Some(Err(error)) => {
                        crate::diagnostics::record(error.diagnostic());
                        continue;
                    }
                    None => return,
                };
                let decoded = {
                    let mut registry = previews.lock().unwrap();
                    if !registry.panel_current(version) {
                        return;
                    }
                    let Ok((uri, decoded)) = registry.panel_image(step, bytes.into()) else {
                        continue;
                    };
                    if update(Some(uri), false).is_err() {
                        return;
                    }
                    decoded
                };
                match decoded.await {
                    Ok(false) => continue,
                    Ok(true) | Err(_) => return,
                }
            }
            let registry = previews.lock().unwrap();
            if registry.panel_current(version) {
                let _ = update(None, false);
            }
        })));
    }

    fn visible(
        &mut self,
        revision: u32,
        selections: Vec<String>,
        focus: Option<String>,
        retain_hidden: bool,
    ) -> Result<()> {
        if focus.as_ref().is_some_and(|s| !selections.contains(s)) {
            return Err(Error::UnknownSelection);
        }
        if selections.len() + usize::from(focus.is_some()) > MAX_VISIBLE {
            return Err(Error::PreviewCapacity);
        }
        let posts = selections
            .iter()
            .map(|s| {
                self.tab
                    .selected
                    .get(s)
                    .cloned()
                    .ok_or(Error::UnknownSelection)
            })
            .collect::<Result<Vec<_>>>()?;
        let events = self.events.clone().ok_or(Error::Stale)?;
        let context = self.tab.context.to_string();
        let previews = self.previews.clone();
        let site = self.site()?;
        site.set_filtered_visible(&posts)
            .map_err(|_| Error::UnknownSelection)?;
        let keep_hidden = retain_hidden
            && focus.is_none()
            && site.selected_post().is_some_and(|p| site.feed().hidden(p));
        if retain_hidden && selections.is_empty() {
            site.pause_focus();
        } else if !keep_hidden {
            site.set_focus(
                focus
                    .as_ref()
                    .and_then(|f| selections.iter().position(|k| k == f))
                    .map(|i| &posts[i]),
            )
            .map_err(|_| Error::UnknownSelection)?;
        }
        #[cfg(target_os = "linux")]
        self.check_inline(&selections, focus.as_deref());
        // Change focus before replacing visibility. Otherwise eviction can clear
        // the old key before we notice that its in-flight request needs aborting.
        let (generation, change) = {
            let mut registry = previews.lock().unwrap();
            let change = registry.select(focus.clone());
            (registry.replace(selections.iter().zip(&posts)), change)
        };
        if let Some(version) = change {
            self.windows.revoke();
            self.tab.focus = focus;
            self.tab.focus_revision = revision;
            self.start_panel_preview(version, false);
        }
        let site = self.site()?;

        self.tab.thumbnails = Some(subscribe(site.thumbnails(), events, move |cards| {
            let cards = previews.lock().unwrap().snapshot(generation, cards)?;
            Some(Event::Thumbnails {
                context: context.clone(),
                revision,
                cards,
            })
        }));
        Ok(())
    }

    pub fn validate_download(&self, key: &str) -> Result<()> {
        self.downloadable(key).map(|_| ())
    }
    fn downloadable(&self, key: &str) -> Result<&VisiblePost> {
        let post = self.tab.selected.get(key).ok_or(Error::UnknownSelection)?;
        if self.quitting {
            return Err(Error::Stale);
        }
        Ok(post)
    }

    fn options(
        &self,
        prefs: &booru_storage::DownloadPreferences,
        choice: Option<PathBuf>,
    ) -> Result<booru_core::DownloadOptions> {
        let fallback = self
            .offline_folder
            .clone()
            .filter(|_| prefs.directory().is_none());
        Ok(prefs.options(choice.or(fallback))?)
    }

    pub fn begin_choice(&self, key: &str) -> Result<String> {
        self.validate_download(key)?;
        let post = self.downloadable(key)?.post();
        if self
            .jobs
            .borrow()
            .iter()
            .any(|j| j.post == post.id && j.state.active())
        {
            return Err(Error::PostActive);
        }
        Ok(self.preferences.snapshot().revision.to_string())
    }

    pub fn directory_writer(&self) -> Arc<Mutex<PreferenceStore>> {
        self.preferences.writer.clone()
    }

    pub fn enqueue(&self, key: &str, choice: Option<PathBuf>) -> Result<Reply> {
        let options = self.options(&self.preferences.snapshot().preferences.downloads, choice)?;
        let clock = Arc::new(booru_storage::local_download_date);
        let id = if key.starts_with("bookmark:") {
            let post = self.live_bookmark(key)?.clone();
            let privacy = if self.tab.private {
                booru_core::Privacy::Private
            } else {
                booru_core::Privacy::Normal
            };
            self.facade
                .enqueue_bookmark_with_privacy(post, options, clock, privacy)?
        } else {
            let post = self.downloadable(key)?;
            self.facade
                .session_enqueue_planned(self.id()?, post, options, clock)?
        };
        let index = self
            .jobs
            .borrow()
            .iter()
            .position(|j| j.id == id)
            .ok_or(Error::UnknownJob)?;
        Ok(Reply::Job {
            job_id: (index + 1).to_string(),
        })
    }

    pub fn validate_batch(&self, token: &str, selections: &[String]) -> Result<()> {
        if self.quitting || self.token() != token {
            return Err(Error::Stale);
        }
        if selections.is_empty() {
            return Err(Error::InvalidArguments);
        }
        Ok(())
    }

    pub fn enqueue_batch(
        &self,
        token: &str,
        mut selections: Vec<String>,
        choice: Option<PathBuf>,
    ) -> Result<Reply> {
        self.validate_batch(token, &selections)?;
        let options = self.options(&self.preferences.snapshot().preferences.downloads, choice)?;
        let mut seen = HashSet::new();
        selections.retain(|key| seen.insert(key.clone()));
        let results = self.facade.session_enqueue_batch(
            self.id()?,
            selections.iter().map(|key| self.tab.selected.get(key)),
            options,
            Arc::new(booru_storage::local_download_date),
        );
        let mut added = 0;
        let mut active = 0;
        let mut unavailable = Vec::new();
        for (key, result) in selections.into_iter().zip(results) {
            match result {
                BatchEnqueue::Added => added += 1,
                BatchEnqueue::Active => active += 1,
                BatchEnqueue::Unavailable => unavailable.push(key),
            }
        }
        Ok(Reply::Batch {
            added,
            active,
            unavailable,
        })
    }

    pub fn copy_post(&self, key: &str, field: super::clipboard::Field) -> Result<String> {
        if key.starts_with("bookmark:") {
            return super::clipboard::post(self.inspected_bookmark(key)?, field);
        }
        let selected = self.downloadable(key)?;
        let post = self
            .facade
            .session_bookmark_post(self.id()?, selected)
            .map_err(|_| Error::Stale)?;
        super::clipboard::post(&post, field)
    }
    pub(super) fn public_page(&self, key: &str) -> Result<Page> {
        if key.starts_with("bookmark:") {
            return Page::post(&self.inspected_bookmark(key)?.id);
        }
        Page::post(&self.downloadable(key)?.post().id)
    }
    pub fn saved(&self, key: &str) -> Result<booru_core::SavedFile> {
        let id = self.job(key)?;
        self.jobs
            .borrow()
            .iter()
            .find(|job| job.id == id && matches!(job.state, booru_core::DownloadState::Succeeded))
            .and_then(|job| job.saved_file.clone())
            .ok_or(Error::InvalidJobState)
    }
    fn job(&self, id: &str) -> Result<JobId> {
        id.parse::<usize>()
            .ok()
            .filter(|n| n.to_string() == id)
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.jobs.borrow().get(i).map(|job| job.id))
            .ok_or(Error::UnknownJob)
    }

    pub fn prevent_close(&mut self) -> bool {
        if !self.jobs.borrow().iter().any(|job| job.state.active()) {
            if self.save_tabs().is_err() {
                self.quitting = false;
                self.confirming = false;
                if let Some(events) = &self.events {
                    let _ = events.send(Event::SaveFailed);
                }
                return true;
            }
            self.revoke_bookmark_commit();
            self.quitting = true;
            return false;
        }
        if !self.quitting
            && !self.confirming
            && let Some(events) = &self.events
        {
            self.confirming = events.send(Event::ConfirmQuit).is_ok();
        }
        true
    }

    pub fn cancel_all(&mut self) -> watch::Receiver<Vec<DownloadJob>> {
        self.revoke_bookmark_commit();
        self.quitting = true;
        let ids: Vec<_> = self
            .jobs
            .borrow()
            .iter()
            .filter(|j| j.state.active())
            .map(|j| j.id)
            .collect();
        for id in ids {
            self.facade.cancel(id);
        }
        self.jobs.clone()
    }

    pub fn measure(&self) -> Option<u64> {
        self.preferences
            .snapshot()
            .preferences
            .unload_memory_bytes
            .map(|_| self.layout.memory_generation)
    }
    pub fn account_generation(&self) -> u64 {
        self.account
    }
    fn site_carry(&mut self, site: &booru_core::SiteId) -> Option<bool> {
        if self.tab.site.as_ref() == Some(site)
            || self.preferences.snapshot().preferences.reset_site
        {
            return None;
        }
        self.site().ok().map(|s| s.feed().temporary())
    }
    pub(super) fn open(&mut self, provider: Arc<dyn Provider>, generation: u64) -> Result<Reply> {
        if provider.site_id().as_str() == "gelbooru" && self.account != generation {
            return Err(Error::Stale);
        }
        let carry = self
            .tab
            .carry
            .or_else(|| self.site_carry(provider.site_id()));
        self.reset();
        self.tab.carry = carry;
        let site = provider.site_id();
        self.tab.defaults = self.preferences.snapshot().uses_default_ratings(site);
        self.tab.ratings = self
            .preferences
            .snapshot()
            .ratings(site, supported(site.as_str()));
        self.tab.site = Some(site.clone());
        self.tab.source = Some(provider);
        self.activate(std::num::NonZeroU32::new(50).unwrap())?;
        self.broadcast_preferences();
        Ok(self.context())
    }

    pub fn execute(&mut self, command: Command) -> Result<Reply> {
        match command {
            Command::CopyPost { .. } => Err(Error::AccessDenied),
            #[cfg(not(target_os = "linux"))]
            Command::Viewer { .. }
            | Command::CloseViewer
            | Command::PlaybackOpen { .. }
            | Command::PlaybackBounds { .. }
            | Command::PlaybackClose { .. } => Err(Error::AccessDenied),
            #[cfg(target_os = "linux")]
            Command::Viewer { .. } | Command::PlaybackOpen { .. } => Err(Error::AccessDenied),
            #[cfg(target_os = "linux")]
            Command::PlaybackBounds {
                selection,
                revision,
                bounds,
            } => self.inline_action(selection, revision, Some(bounds)),
            #[cfg(target_os = "linux")]
            Command::PlaybackClose {
                selection,
                revision,
            } => self.inline_action(selection, revision, None),
            #[cfg(target_os = "linux")]
            Command::CloseViewer => {
                self.end_view();
                Ok(Reply::Done)
            }
            Command::LocalMediaDiscard { key } => self.discard_media(&key),
            Command::LocalMediaView { .. }
            | Command::LocalMediaRemove { .. }
            | Command::LocalMediaList { .. }
            | Command::LocalMediaOpen { .. }
            | Command::LocalMediaScan
            | Command::LocalMediaImport { .. }
            | Command::LocalMediaRelink { .. }
            | Command::LocalMediaAddDownload { .. }
            | Command::BookmarkPrepare { .. }
            | Command::BookmarkSave { .. }
            | Command::BookmarkList { .. }
            | Command::BookmarkKeys { .. }
            | Command::BookmarkRemove { .. }
            | Command::BookmarkVisible { .. }
            | Command::BookmarkInspect { .. }
            | Command::BookmarkArt { .. }
            | Command::BookmarkEdit { .. }
            | Command::BookmarkRelease
            | Command::BookmarkImport { .. }
            | Command::BookmarkExport { .. } => Err(Error::AccessDenied),
            Command::Reveal { token, shown } => self.reveal(&token, shown),
            Command::Why { selection } => Ok(Reply::Reasons {
                reasons: self.reasons(&selection)?,
            }),
            Command::Rules
            | Command::RuleTarget
            | Command::EditRules { .. }
            | Command::TransferStyle { .. }
            | Command::ImportRules
            | Command::ExportRules { .. }
            | Command::LocateRule { .. } => Err(Error::AccessDenied),
            Command::Preferences => self.preferences_reply(),
            Command::EditPreferences { revision, edit } => {
                self.preference_edit(&self.client.to_string(), true, &revision, edit)
            }
            Command::Service { .. }
            | Command::PickPreferenceFolder
            | Command::ClearHistory
            | Command::OpenSettings
            | Command::SwitchSite { .. } => Err(Error::AccessDenied),
            Command::SearchChoices { context } if context == self.tab.context.to_string() => {
                self.search_choices()
            }
            Command::SearchChoices { .. } => Err(Error::Stale),
            Command::FavoriteTag { selection, tag } => self.favorite_tag(selection, tag),
            Command::View => Err(Error::AccessDenied),
            Command::GrantView { selection } => {
                if self.tab.focus.as_ref() != Some(&selection) {
                    return Err(Error::UnknownSelection);
                }
                self.windows.grant(selection)?;
                Ok(Reply::Done)
            }
            Command::ChooseSite { site } => {
                let site = preferences::site_id(&site)?;
                if self.tab.site.as_ref() != Some(&site) {
                    let carry = self.site_carry(&site);
                    self.reset();
                    self.tab.carry = carry;
                    self.tab.site = Some(site);
                    self.broadcast_preferences();
                }
                Ok(self.context())
            }
            Command::Open { .. } | Command::SaveGelbooru { .. } => {
                unreachable!("handled asynchronously")
            }
            Command::Close => {
                self.reset();

                Ok(self.context())
            }
            Command::Policy { .. } | Command::ChangePolicy { .. } => Err(Error::AccessDenied),
            Command::NewTab { private } => {
                let key = self.layout.allocate();
                self.switch(
                    key,
                    Tab {
                        private,
                        ..Default::default()
                    },
                )
            }
            Command::Activate { tab } => {
                let other = self.parked.remove(&tab).ok_or(Error::Stale)?;
                self.switch(tab.parse().map_err(|_| Error::Stale)?, other)
            }
            Command::DropTab { tab } => self.close_parked(tab),
            Command::DraftTab {
                site,
                tags,
                private,
            } => self.draft(site, tags, private),
            Command::Reorder { keys } => self.reorder(keys),
            Command::Remember {
                anchor,
                offset,
                width,
                display,
            } => self.remember(anchor, offset, width, display),
            Command::StartupTabs => self.startup(),
            Command::DuplicateTab { tab } => self.duplicate(tab),
            Command::ReopenTab => self.reopen(),
            Command::Sweep => Err(Error::AccessDenied),
            Command::Unload { tab } => {
                let id = self
                    .parked
                    .get(&tab)
                    .and_then(|t| t.id)
                    .ok_or(Error::Stale)?;
                if !self
                    .snapshots
                    .unload(&mut self.facade, id)
                    .map_err(|_| Error::Unavailable)?
                {
                    return Err(Error::Stale);
                }
                Ok(Reply::Done)
            }
            Command::Resume => Ok(self.resume()),
            Command::Ratings => Ok(self.context()),
            Command::SetRatings { ratings } => {
                let ratings: RatingSelection = ratings.try_into()?;
                if let Some(provider) = self.tab.source.clone() {
                    let site = provider.site_id();
                    let defaults = ratings == RatingSelection::Default;
                    let ratings = ratings.for_site(supported(site.as_str()));
                    self.apply_ratings(site, ratings, defaults, false);
                } else {
                    self.tab.ratings = ratings;
                }
                Ok(self.context())
            }
            Command::Suggest {
                revision,
                prefix,
                limit,
            } => {
                let events = self.events.clone().ok_or(Error::Stale)?;
                let context = self.tab.context.to_string();
                self.tab.suggestions = None;
                if !self.preferences.snapshot().preferences.suggestions {
                    return Ok(Reply::Done);
                }
                let site = self.site()?;
                site.set_input(&prefix, limit);
                self.tab.suggestions = Some(subscribe(site.suggestions(), events, move |state| {
                    Some(Event::Suggestions {
                        context: context.clone(),
                        revision,
                        state: state.into(),
                    })
                }));
                Ok(Reply::Done)
            }
            Command::KeepRunning => {
                self.confirming = false;
                Ok(Reply::Done)
            }
            Command::OpenSaved { .. }
            | Command::OpenPost { .. }
            | Command::SaveAs { .. }
            | Command::TemplatePreview { .. }
            | Command::CancelAndQuit => Err(Error::InvalidArguments),
            Command::Visible {
                revision,
                selections,
                focus,
                retain_hidden,
            } => {
                self.visible(revision, selections, focus, retain_hidden)?;
                Ok(Reply::Done)
            }
            Command::PanelPreviewDecoded { uri, success } => {
                self.previews.lock().unwrap().panel_decoded(&uri, success);
                Ok(Reply::Done)
            }
            Command::RetryThumbnail { selection } => {
                let post = self
                    .tab
                    .selected
                    .get(&selection)
                    .cloned()
                    .ok_or(Error::UnknownSelection)?;
                let previews = self.previews.clone();
                let mut registry = previews.lock().unwrap();
                if !registry.contains(&selection) || !self.site()?.retry_thumbnail(&post) {
                    return Err(Error::UnknownSelection);
                }
                registry.retry(&selection);
                Ok(Reply::Done)
            }
            Command::Enqueue { selection } => self.enqueue(&selection, None),
            Command::EnqueueBatch {
                token,
                selections,
                choose_folder: false,
            } => self.enqueue_batch(&token, selections, None),
            Command::EnqueueBatch { .. } => Err(Error::AccessDenied),
            Command::DownloadPreview { selection } => {
                let post = self.downloadable(&selection)?;
                let opts =
                    self.options(&self.preferences.snapshot().preferences.downloads, None)?;
                let preview = self.facade.session_download_preview(
                    self.id()?,
                    post,
                    &opts,
                    booru_storage::local_download_date().ok(),
                )?;
                Ok(Reply::PreviewPath {
                    path: preview.path.to_string_lossy().into_owned(),
                    quality: dto::quality(preview.quality),
                })
            }
            Command::Jobs => Ok(Reply::Jobs {
                jobs: dto::jobs(&self.jobs.borrow()),
            }),
            Command::Cancel { job_id } => {
                let status = match self.facade.cancel(self.job(&job_id)?) {
                    CancelResult::Requested => "requested",
                    CancelResult::TooLate => "too_late",
                    CancelResult::UnknownJob => return Err(Error::UnknownJob),
                };
                Ok(Reply::Cancel { status })
            }
            Command::Retry { job_id } => {
                if self.quitting {
                    return Err(Error::Stale);
                }
                self.facade.retry(self.job(&job_id)?)?;
                Ok(Reply::Job { job_id })
            }
            Command::Disconnect => {
                self.invalidate_library();
                self.reset();

                self.events = None;
                self.queue = None;
                Ok(Reply::Done)
            }
            Command::Search { .. } | Command::LoadMore { .. } => {
                unreachable!("handled asynchronously")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::offline;

    #[tokio::test]
    async fn panel_quality_from_every_site_reaches_the_internal_image_protocol() {
        use booru_core::PanelPreviewQuality::{Original, Sample, Thumbnail};
        use serde_json::Value;

        async fn next(
            events: &mut tokio::sync::mpsc::UnboundedReceiver<Value>,
            kind: &str,
        ) -> Value {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                loop {
                    let event = events.recv().await.unwrap();
                    if event["kind"] == kind {
                        return event;
                    }
                }
            })
            .await
            .expect("missing panel event")
        }

        for site in ["danbooru", "yande.re", "gelbooru"] {
            let previews = Previews::default();
            let mut s = offline::start(previews.clone()).unwrap();
            let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
            s.connect(Channel::new(move |body| {
                let _ = send.send(body.deserialize::<Value>().unwrap());
                Ok(())
            }));
            s.open((s.provider)(site).unwrap(), s.account_generation())
                .unwrap();
            let context = s.tab.context.to_string();
            let result = s
                .search(
                    &context,
                    1,
                    vec!["panelquality".into()],
                    PageRequest {
                        number: 1.try_into().unwrap(),
                        size: 50.try_into().unwrap(),
                    },
                )
                .unwrap()
                .await;
            let Reply::Page { posts, .. } = s.finish(&context, 1, result).unwrap() else {
                panic!()
            };
            let selections: HashMap<_, _> = posts
                .into_iter()
                .map(|row| {
                    (
                        s.tab.selected[&row.selection].post().id.number,
                        row.selection,
                    )
                })
                .collect();
            let response = |uri: &str| {
                let key = uri.rsplit('/').next().unwrap();
                let request = tauri::http::Request::get(format!("booru-preview://localhost/{key}"))
                    .body(vec![])
                    .unwrap();
                previews.lock().unwrap().response("main", &request)
            };
            let first = selections[&1].clone();
            s.visible(1, vec![first.clone()], Some(first.clone()), false)
                .unwrap();
            let sample = next(&mut events, "sample").await;
            let sample = sample["uri"].as_str().unwrap();
            assert_eq!(response(sample).headers()["content-type"], "image/webp");
            assert_eq!(
                s.preferences.snapshot().preferences.panel_preview_quality,
                Sample
            );
            s.previews.lock().unwrap().panel_decoded(sample, true);

            let revision = s.preferences.snapshot().revision;
            let saved = s
                .preferences
                .apply(revision, |prefs| prefs.welcome_completed = true)
                .unwrap();
            s.preference_edit(
                "settings",
                false,
                &saved.revision.to_string(),
                preferences::PreferenceEdit::PanelPreviewQuality { quality: Original },
            )
            .unwrap();

            assert_eq!(response(sample).status(), 404);
            assert_eq!(next(&mut events, "sample").await["pending"], true);
            let image = next(&mut events, "sample").await;
            let uri = image["uri"].as_str().unwrap();
            assert_eq!(image["revision"], 1);
            assert_eq!(response(uri).body(), include_bytes!("../../icons/icon.png"));
            s.previews.lock().unwrap().panel_decoded(uri, true);

            for (number, expected) in [
                (2, "image/png"),
                (3, "image/webp"),
                (4, "image/png"),
                (5, "image/webp"),
                (6, ""),
                (7, "image/webp"),
                (8, "image/webp"),
                (9, "image/png"),
                (10, "image/webp"),
            ] {
                if site == "yande.re" && matches!(number, 7 | 8) {
                    continue;
                }
                let key = selections[&u64::from(number)].clone();
                s.visible(number, vec![key.clone()], Some(key), false)
                    .unwrap();
                let chosen = next(&mut events, "sample").await;
                let Some(uri) = chosen["uri"].as_str() else {
                    assert_eq!(expected, "", "{site} #{number}");
                    continue;
                };
                assert_eq!(
                    response(uri).headers()["content-type"],
                    expected,
                    "{site} #{number}"
                );
                if matches!(number, 4 | 9) {
                    s.previews.lock().unwrap().panel_decoded(uri, false);
                    let fallback = next(&mut events, "sample").await;
                    assert_eq!(response(uri).status(), 404);
                    if number == 9 {
                        assert!(fallback["uri"].is_null());
                        continue;
                    }
                    let fallback = fallback["uri"].as_str().unwrap();
                    assert_eq!(response(fallback).headers()["content-type"], "image/webp");
                    s.previews.lock().unwrap().panel_decoded(uri, false);
                    assert_eq!(response(fallback).status(), 200);
                    s.previews.lock().unwrap().panel_decoded(fallback, true);
                } else {
                    s.previews.lock().unwrap().panel_decoded(uri, true);
                }
            }

            s.preference_edit(
                "settings",
                false,
                &s.preferences.snapshot().revision.to_string(),
                preferences::PreferenceEdit::PanelPreviewQuality { quality: Thumbnail },
            )
            .unwrap();
            let event = next(&mut events, "sample").await;
            assert_eq!(event["revision"], 10);
            assert!(event["uri"].is_null());
            assert!(s.tab.sample.is_none());
            assert_eq!(
                s.preferences.snapshot().preferences.downloads.quality(),
                booru_core::DownloadQuality::Original
            );
            assert_eq!(
                s.preferences.snapshot().preferences.viewer.quality,
                booru_storage::ViewerMode::OnDemand
            );
            let saved: Value = serde_json::from_slice(
                &std::fs::read(s.paths.config_dir().join("gui.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(saved["preferences"]["panel_preview_quality"], "thumbnail");
        }
    }

    #[tokio::test]
    async fn leaving_the_viewport_releases_the_sample_task() {
        let mut s = offline::start(Previews::default()).unwrap();
        s.connect(Channel::new(|_| Ok(())));
        s.open((s.provider)("yande.re").unwrap(), s.account_generation())
            .unwrap();
        let context = s.tab.context.to_string();
        let page = s
            .search(
                &context,
                1,
                vec![],
                PageRequest {
                    number: 1.try_into().unwrap(),
                    size: 50.try_into().unwrap(),
                },
            )
            .unwrap()
            .await;
        let Reply::Page { posts, .. } = s.finish(&context, 1, page).unwrap() else {
            panic!()
        };
        let key = posts[0].selection.clone();
        s.visible(1, vec![key.clone()], Some(key), false).unwrap();
        let task = s.tab.sample.as_ref().unwrap().0.abort_handle();
        s.visible(2, vec![], None, false).unwrap();
        tokio::task::yield_now().await;
        assert!(task.is_finished());
    }
    #[tokio::test]
    async fn hidden_panel_loses_metadata_and_favorite_permission() {
        let mut s = offline::start(Previews::default()).unwrap();
        s.connect(Channel::new(|_| Ok(())));
        s.open((s.provider)("yande.re").unwrap(), s.account_generation())
            .unwrap();
        let context = s.tab.context.to_string();
        let page = s
            .search(
                &context,
                1,
                vec![],
                PageRequest {
                    number: 1.try_into().unwrap(),
                    size: 50.try_into().unwrap(),
                },
            )
            .unwrap()
            .await;
        let Reply::Page { posts, .. } = s.finish(&context, 1, page).unwrap() else {
            panic!()
        };
        let key = posts[0].selection.clone();
        s.visible(1, vec![key.clone()], Some(key.clone()), false)
            .unwrap();
        use booru_core::blacklist::*;
        let site = s.tab.site.clone().unwrap();
        let rules = ActiveRules::new(
            site,
            true,
            &[Rule {
                id: RuleId(1),
                scope: Scope::Global,
                enabled: true,
                except: Default::default(),
                expression: Expression::parse("sky").unwrap().unwrap(),
            }],
        );
        assert!(s.site().unwrap().replace_filtered_rules(rules));
        let Reply::Resumed {
            hidden_selection,
            selected,
            posts,
            ..
        } = s.resume()
        else {
            panic!()
        };
        assert!(hidden_selection && posts.is_empty());
        assert!(selected.is_none());
        s.visible(2, vec![], None, true).unwrap();
        assert!(matches!(
            s.resume(),
            Reply::Resumed {
                hidden_selection: true,
                selected: None,
                ..
            }
        ));
        s.visible(3, vec![], None, false).unwrap();
        assert!(s.site().unwrap().selected_post().is_none());
        assert!(s.favorite_tag(key, "sky".into()).is_err());
    }
}
