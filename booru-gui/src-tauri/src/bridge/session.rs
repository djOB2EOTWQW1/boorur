use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{
    dto::{self, Command, Error, Event, Reply, Result},
    preview::{MAX_VISIBLE, Registry},
};
#[cfg(not(feature = "bridge-offline"))]
use booru_api::{
    danbooru::DanbooruProvider, download::HttpOriginalSource, thumbnails::HttpThumbnailSource,
    yandere::YandereProvider,
};
use booru_core::{
    AppFacade, CancelResult, DownloadJob, JobId, PageRequest, PostId, Provider, RatingSelection,
    SearchPage, SearchQuery, SelectedPost, SiteSession, Tag,
};
#[cfg(not(feature = "bridge-offline"))]
use booru_storage::{
    AppConfig, AppPaths, CachePolicy, CacheStore, DiskThumbnailCache, open_profile,
};
use booru_storage::{DiskDownloadStore, FileStore};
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
    let config = AppConfig::load(paths).map_err(|_| Error::Unavailable)?;
    let cache = CacheStore::open(paths, CachePolicy::default()).map_err(|_| Error::Unavailable)?;
    let store = Arc::new(DiskDownloadStore::from_paths(paths));
    let facade = AppFacade::new(
        Arc::new(HttpThumbnailSource::new().map_err(|_| Error::Unavailable)?),
        Arc::new(DiskThumbnailCache::new(cache)),
        Arc::new(HttpOriginalSource::new().map_err(|_| Error::Unavailable)?),
        store.clone(),
    );
    Ok(Session::new(
        facade,
        config.ratings,
        store,
        paths.downloads_dir(),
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
    ))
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
    map: impl Fn(T) -> Option<Event> + Send + 'static,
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

#[derive(Clone)]
struct Cursor {
    revision: u32,
    query: SearchQuery,
    page: PageRequest,
}

pub struct Session {
    facade: AppFacade,
    pub(super) provider: fn(&str) -> Result<Arc<dyn Provider>>,
    ratings: RatingSelection,
    default_store: Arc<DiskDownloadStore>,
    default_folder: PathBuf,
    folder: PathBuf,
    quitting: bool,
    sample: Option<Subscription>,
    client: u64,
    context: u64,
    search_revision: u32,
    next: Option<Cursor>,
    pending: Option<(Cursor, bool)>,
    seen: HashSet<PostId>,
    selected: HashMap<String, SelectedPost>,
    previews: Previews,
    events: Option<Channel<Event>>,
    queue: Option<Subscription>,
    suggestions: Option<Subscription>,
    thumbnails: Option<Subscription>,
    jobs: watch::Receiver<Vec<DownloadJob>>,
    // The session owns cleanup, independently of any tasks that still hold media adapters.
    #[cfg(any(test, feature = "bridge-offline"))]
    pub(super) offline_root: Option<tempfile::TempDir>,
}

impl Session {
    pub fn new(
        facade: AppFacade,
        ratings: RatingSelection,
        default_store: Arc<DiskDownloadStore>,
        default_folder: PathBuf,
        previews: Previews,
        provider: fn(&str) -> Result<Arc<dyn Provider>>,
    ) -> Self {
        let jobs = facade.downloads();
        Self {
            facade,
            provider,
            ratings,
            default_store,
            folder: default_folder.clone(),
            default_folder,
            quitting: false,
            sample: None,
            client: 0,
            context: 0,
            search_revision: 0,
            next: None,
            pending: None,
            seen: HashSet::new(),
            selected: HashMap::new(),
            previews,
            events: None,
            queue: None,
            suggestions: None,
            thumbnails: None,
            jobs,
            #[cfg(any(test, feature = "bridge-offline"))]
            offline_root: None,
        }
    }

    pub fn connect(&mut self, events: Channel<Event>) -> String {
        self.reset();
        self.facade.close_site();
        self.client += 1;
        self.queue = Some(subscribe(self.jobs.clone(), events.clone(), |jobs| {
            Some(Event::Queue {
                jobs: dto::jobs(&jobs),
            })
        }));
        self.events = Some(events);
        self.client.to_string()
    }

    pub fn check_client(&self, client: &str) -> Result<()> {
        if self.events.is_some() && self.client.to_string() == client {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }

    fn site(&mut self) -> Result<&mut SiteSession> {
        self.facade.site().ok_or(Error::SiteRequired)
    }

    fn clear_page(&mut self) {
        self.sample = None;
        self.thumbnails = None;
        self.previews.lock().unwrap().replace(std::iter::empty());
        self.selected.clear();
        self.seen.clear();
        self.next = None;
        self.pending = None;
        if let Some(site) = self.facade.site() {
            site.set_visible(&[]);
        }
    }

    fn reset(&mut self) {
        self.clear_page();
        self.suggestions = None;
        if let Some(site) = self.facade.site() {
            site.set_input("", None);
        }
        self.context += 1;
        self.search_revision = 0;
    }

    fn context(&self) -> Reply {
        Reply::Context {
            context: self.context.to_string(),
            ratings: (&self.ratings).into(),
        }
    }

    pub fn search(
        &mut self,
        context: &str,
        revision: u32,
        tags: Vec<String>,
        page: PageRequest,
    ) -> Result<impl Future<Output = Result<SearchPage>> + Send + use<>> {
        if self.facade.site().is_none() {
            return Err(Error::SiteRequired);
        }
        if self.context.to_string() != context || revision <= self.search_revision {
            return Err(Error::Stale);
        }
        self.search_revision = revision;
        self.pending = None;
        let tags = tags
            .iter()
            .map(|s| Tag::new(s))
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::InvalidArguments)?;
        let query = SearchQuery {
            tags,
            ratings: self.ratings.clone(),
        };
        let request = self.site()?.search(&query, page);
        self.pending = Some((
            Cursor {
                revision,
                query,
                page,
            },
            false,
        ));
        Ok(async move { Ok(request.await?) })
    }

    pub fn load_more(
        &mut self,
        context: &str,
        revision: u32,
        after: u32,
    ) -> Result<impl Future<Output = Result<SearchPage>> + Send + use<>> {
        let next = self.next.as_ref().ok_or(Error::Stale)?;
        if self.context.to_string() != context
            || revision <= self.search_revision
            || self.pending.is_some()
            || after != next.revision
        {
            return Err(Error::Stale);
        }
        let mut next = next.clone();
        let request = self.site()?.search(&next.query, next.page);
        self.search_revision = revision;
        next.revision = revision;
        self.pending = Some((next, true));
        Ok(async move { Ok(request.await?) })
    }

    pub fn finish(
        &mut self,
        context: &str,
        revision: u32,
        result: Result<SearchPage>,
    ) -> Result<Reply> {
        if self.context.to_string() != context || revision != self.search_revision {
            return Err(Error::Stale);
        }
        // Commit the continuation only on success. A retry still targets the same page.
        let (mut cursor, append) = self.pending.take().ok_or(Error::Stale)?;
        let page = result?;
        if !append {
            self.clear_page();
        }
        self.next = if page.has_next {
            cursor.page.number.checked_add(1).map(|number| {
                cursor.page.number = number;
                cursor
            })
        } else {
            None
        };
        let mut posts = Vec::with_capacity(page.posts.len());
        for (index, post) in page.posts.into_iter().enumerate() {
            if !self.seen.insert(post.post().id.clone()) {
                continue;
            }
            let key = format!("{context}-{revision}-{index}");
            posts.push(dto::Post::new(key.clone(), &post));
            self.selected.insert(key, post);
        }
        Ok(Reply::Page {
            posts,
            skipped: page.skipped.into_iter().map(Into::into).collect(),
            has_next: self.next.is_some(),
        })
    }

    fn visible(
        &mut self,
        revision: u32,
        selections: Vec<String>,
        focus: Option<String>,
    ) -> Result<()> {
        if focus.as_ref().is_some_and(|s| !selections.contains(s)) {
            return Err(Error::UnknownSelection);
        }
        if selections.len() + usize::from(focus.is_some()) > MAX_VISIBLE {
            return Err(Error::PreviewCapacity);
        }
        let posts = selections
            .iter()
            .map(|s| self.selected.get(s).cloned().ok_or(Error::UnknownSelection))
            .collect::<Result<Vec<_>>>()?;
        let events = self.events.clone().ok_or(Error::Stale)?;
        let previews = self.previews.clone();
        self.site()?;
        // Change focus before replacing visibility. Otherwise eviction can clear
        // the old key before we notice that its in-flight request needs aborting.
        let (generation, change) = {
            let mut registry = previews.lock().unwrap();
            let change = registry.select(focus.clone());
            (registry.replace(selections.iter().zip(&posts)), change)
        };
        if let Some(version) = change {
            self.sample = None;
            if let Some(selection) = focus {
                let request = self.facade.sample(&self.selected[&selection]);
                let registry = previews.clone();
                let channel = events.clone();
                self.sample = Some(Subscription(tokio::spawn(async move {
                    // A missing URL, fetch failure or rejected image ends the loading state too.
                    let uri = match request {
                        Some(request) => request.await.ok().and_then(|bytes| {
                            registry.lock().unwrap().sample(version, bytes.into())
                        }),
                        None => None,
                    };
                    let _ = channel.send(Event::Sample {
                        revision,
                        selection,
                        uri,
                    });
                })));
            }
        }
        let site = self.site()?;
        site.set_visible(&posts);
        self.thumbnails = Some(subscribe(site.thumbnails(), events, move |cards| {
            let cards = previews.lock().unwrap().snapshot(generation, cards)?;
            Some(Event::Thumbnails { revision, cards })
        }));
        Ok(())
    }

    fn downloadable(&self, key: &str) -> Result<&SelectedPost> {
        let post = self.selected.get(key).ok_or(Error::UnknownSelection)?;
        if self.quitting {
            return Err(Error::Stale);
        }
        if self.folder.to_str().is_none() {
            return Err(Error::FileFailed);
        }
        Ok(post)
    }

    pub fn download(
        &self,
        key: &str,
    ) -> Result<impl Future<Output = Result<Reply>> + Send + use<>> {
        let request = self.facade.download(self.downloadable(key)?);
        Ok(async move {
            let saved = request.await.map_err(|e| Error::from(&e))?;
            Ok(Reply::Downloaded {
                post: (&saved.id).into(),
                file: (&saved.file).into(),
            })
        })
    }

    fn job(&self, id: &str) -> Result<JobId> {
        id.parse::<usize>()
            .ok()
            .filter(|n| n.to_string() == id)
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.jobs.borrow().get(i).map(|job| job.id))
            .ok_or(Error::UnknownJob)
    }

    pub fn folder(&self) -> Reply {
        Reply::Folder {
            path: self.folder.to_str().map(str::to_owned),
            is_default: self.folder == self.default_folder,
        }
    }

    pub fn set_folder(&mut self, chosen: Option<PathBuf>) -> Result<Reply> {
        let (folder, store) = match chosen {
            Some(path) => {
                if !path.is_absolute() || path.to_str().is_none() {
                    return Err(Error::InvalidFolder);
                }
                let store = self
                    .default_store
                    .with_files(FileStore::in_directory(&path));
                (path, Arc::new(store))
            }
            None => (self.default_folder.clone(), self.default_store.clone()),
        };
        self.folder = folder;
        self.facade.set_download_store(store);
        Ok(self.folder())
    }

    pub fn prevent_close(&mut self) -> bool {
        if !self.jobs.borrow().iter().any(|job| job.state.active()) {
            self.quitting = true;
            return false;
        }
        if !self.quitting
            && let Some(events) = &self.events
        {
            let _ = events.send(Event::ConfirmQuit);
        }
        true
    }

    pub fn cancel_all(&mut self) -> watch::Receiver<Vec<DownloadJob>> {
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

    pub(super) fn open(&mut self, provider: Arc<dyn Provider>) -> Reply {
        self.reset();
        self.facade.open_site(provider);
        self.context()
    }

    pub fn execute(&mut self, command: Command) -> Result<Reply> {
        match command {
            Command::Open { .. } | Command::SaveGelbooru { .. } => {
                unreachable!("handled asynchronously")
            }
            Command::Close => {
                self.reset();
                self.facade.close_site();
                Ok(self.context())
            }
            Command::Ratings => Ok(self.context()),
            Command::SetRatings { ratings } => {
                let ratings = ratings.try_into()?;
                self.reset();
                self.ratings = ratings;
                Ok(self.context())
            }
            Command::Suggest {
                revision,
                prefix,
                limit,
            } => {
                let events = self.events.clone().ok_or(Error::Stale)?;
                self.suggestions = None;
                let site = self.site()?;
                site.set_input(&prefix, limit);
                self.suggestions = Some(subscribe(site.suggestions(), events, move |state| {
                    Some(Event::Suggestions {
                        revision,
                        state: state.into(),
                    })
                }));
                Ok(Reply::Done)
            }
            Command::Folder => Ok(self.folder()),
            Command::DefaultFolder => self.set_folder(None),
            Command::SelectFolder {} | Command::CancelAndQuit => Err(Error::InvalidArguments),
            Command::Visible {
                revision,
                selections,
                focus,
            } => {
                self.visible(revision, selections, focus)?;
                Ok(Reply::Done)
            }
            Command::Enqueue { selection } => {
                let id = self.facade.enqueue(self.downloadable(&selection)?);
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
                self.reset();
                self.facade.close_site();
                self.events = None;
                self.queue = None;
                Ok(Reply::Done)
            }
            Command::Search { .. } | Command::LoadMore { .. } | Command::Download { .. } => {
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
    async fn leaving_the_viewport_releases_the_sample_task() {
        let mut s = offline::start(Previews::default()).unwrap();
        s.connect(Channel::new(|_| Ok(())));
        s.open((s.provider)("yande.re").unwrap());
        let context = s.context.to_string();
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
        s.visible(1, vec![key.clone()], Some(key)).unwrap();
        let task = s.sample.as_ref().unwrap().0.abort_handle();
        s.visible(2, vec![], None).unwrap();
        tokio::task::yield_now().await;
        assert!(task.is_finished());
    }
}
