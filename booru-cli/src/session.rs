use std::{collections::HashMap, io, sync::Arc};

use booru_core::{
    AppFacade, AutocompleteState, CancelResult, DownloadJob, DownloadState, JobId, PageRequest,
    Provider, RatingSelection, RetryError, SearchQuery, SelectedPost, SiteSession, SkipReason, Tag,
    ThumbnailCard,
};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::protocol::{self, Command, Error, VERSION};

type OpenSite = dyn Fn(&str) -> Result<Arc<dyn Provider>, Error>;

pub struct Session {
    downloads_enabled: bool,
    facade: AppFacade,
    open: Box<OpenSite>,
    ratings: RatingSelection,
    selected: HashMap<u64, SelectedPost>,
    next_selection: u64,
    cards: Option<watch::Receiver<Vec<ThumbnailCard>>>,
    jobs: watch::Receiver<Vec<DownloadJob>>,
}

impl Session {
    pub fn new(
        facade: AppFacade,
        ratings: RatingSelection,
        open: impl Fn(&str) -> Result<Arc<dyn Provider>, Error> + 'static,
        downloads_enabled: bool,
    ) -> Self {
        let jobs = facade.downloads();
        Self {
            facade,
            downloads_enabled,
            open: Box::new(open),
            ratings,
            selected: HashMap::new(),
            next_selection: 1,
            cards: None,
            jobs,
        }
    }

    fn site(&mut self) -> Result<&mut SiteSession, Error> {
        self.facade
            .site()
            .ok_or_else(|| Error::new("site_required", "open a site first"))
    }

    fn clear_selection(&mut self) {
        self.selected.clear();
        if let Some(site) = self.facade.site() {
            site.set_visible(&[]);
        }
    }

    fn selection(&self, handle: u64) -> Result<&SelectedPost, Error> {
        self.selected
            .get(&handle)
            .ok_or_else(|| Error::new("unknown_selection", "selection is not on the current page"))
    }

    // The queue snapshot is in submission order and retains terminal jobs.
    fn job_id(&self, wire_id: u64) -> Result<JobId, Error> {
        let index = wire_id.checked_sub(1).and_then(|i| usize::try_from(i).ok());
        index
            .and_then(|i| self.jobs.borrow().get(i).map(|job| job.id))
            .ok_or_else(|| Error::new("unknown_job", "unknown job_id"))
    }

    fn queue_snapshot(&self) -> Value {
        let jobs: Vec<_> = self
            .jobs
            .borrow()
            .iter()
            .enumerate()
            .map(|(index, job)| protocol::job(index as u64 + 1, job))
            .collect();
        json!({"jobs":jobs})
    }

    async fn execute(&mut self, command: Command) -> Result<Value, Error> {
        match command {
            Command::Open { site } => {
                let provider = (self.open)(&site)?;
                self.selected.clear();
                self.cards = Some(self.facade.open_site(provider).thumbnails());
                Ok(json!({"site":site}))
            }
            Command::Ratings {} => Ok(protocol::ratings(&self.ratings)),
            Command::SetRatings { ratings } => {
                let new = ratings.selection()?;
                if new != self.ratings {
                    self.clear_selection();
                    self.ratings = new;
                }
                Ok(protocol::ratings(&self.ratings))
            }
            Command::Suggest { prefix, limit } => {
                let site = self.site()?;
                site.set_input(&prefix, limit);
                let mut rx = site.suggestions();
                let state = rx
                    .wait_for(|s| matches!(s, AutocompleteState::Ready(_)))
                    .await
                    .map_err(|e| Error::new("session_closed", e))?;
                let AutocompleteState::Ready(result) = &*state else {
                    unreachable!()
                };
                let suggestions: Vec<_> = result
                    .as_ref()
                    .map_err(Clone::clone)?
                    .iter()
                    .map(|s| json!({"name":s.name.as_str(),"post_count":s.post_count}))
                    .collect();
                Ok(json!({"suggestions":suggestions}))
            }
            Command::Search { tags, page, size } => {
                let tags = tags
                    .iter()
                    .map(|name| Tag::new(name))
                    .collect::<Result<_, _>>()
                    .map_err(|e| Error::new("invalid_arguments", e))?;
                let query = SearchQuery {
                    tags,
                    ratings: self.ratings.clone(),
                };
                let result = self
                    .site()?
                    .search(&query, PageRequest { number: page, size })
                    .await?;
                self.clear_selection();
                let mut posts = Vec::new();
                for selection in result.posts {
                    let handle = self.next_selection;
                    self.next_selection += 1;
                    let post = selection.post();
                    posts.push(json!({"selection":handle,"post":protocol::post_id(&post.id),
                        "rating":protocol::rating_name(post.rating),
                        "tags":post.tags.iter().map(Tag::as_str).collect::<Vec<_>>(),
                        "has_preview":post.preview_url().is_some(),"has_original":post.download_url().is_ok()}));
                    self.selected.insert(handle, selection);
                }
                let skipped: Vec<_> = result
                    .skipped
                    .into_iter()
                    .map(|skip| {
                        let SkipReason::UnknownRating { code } = skip.reason;
                        json!({"number":skip.id,"reason":"unknown_rating","rating_code":code})
                    })
                    .collect();
                Ok(json!({"posts":posts,"skipped":skipped,"has_next":result.has_next}))
            }
            Command::Visible { selections } => {
                let posts = selections
                    .into_iter()
                    .map(|s| self.selection(s).cloned())
                    .collect::<Result<Vec<_>, _>>()?;
                self.site()?.set_visible(&posts);
                Ok(json!({}))
            }
            Command::Download { .. }
            | Command::Add { .. }
            | Command::Status {}
            | Command::Cancel { .. }
            | Command::Retry { .. }
                if !self.downloads_enabled =>
            {
                Err(Error::new(
                    "command_unavailable",
                    "online sessions support browsing only",
                ))
            }
            Command::Download { selection } => {
                let post = self.selection(selection)?;
                let saved = self
                    .facade
                    .download(post)
                    .await
                    .map_err(|e| protocol::download_error(&e))?;
                Ok(protocol::downloaded(&saved.id, &saved.file))
            }
            Command::Add { selection } => {
                let id = self.facade.enqueue(self.selection(selection)?);
                let index = self
                    .jobs
                    .borrow()
                    .iter()
                    .position(|job| job.id == id)
                    .expect("enqueued job is retained");
                Ok(json!({"job_id":index as u64 + 1}))
            }
            Command::Status {} => Ok(self.queue_snapshot()),
            Command::Cancel { job_id } => {
                let status = match self.facade.cancel(self.job_id(job_id)?) {
                    CancelResult::Requested => "requested",
                    CancelResult::TooLate => "too_late",
                    CancelResult::UnknownJob => {
                        return Err(Error::new("unknown_job", "unknown job_id"));
                    }
                };
                Ok(json!({"job_id":job_id,"status":status}))
            }
            Command::Retry { job_id } => {
                self.facade.retry(self.job_id(job_id)?).map_err(|error| {
                    let code = match error {
                        RetryError::InvalidState => "invalid_job_state",
                        RetryError::PostActive(_) => "post_active",
                        RetryError::UnknownJob => "unknown_job",
                    };
                    Error::new(code, error)
                })?;
                Ok(json!({"job_id":job_id}))
            }
            Command::Unknown => Err(Error::new("unknown_command", "unknown command")),
        }
    }

    pub async fn run(
        mut self,
        mut input: mpsc::Receiver<io::Result<Vec<u8>>>,
        mut output: impl io::Write,
    ) -> io::Result<()> {
        let mut eof = false;
        loop {
            if eof && self.finished() {
                break;
            }
            let message = tokio::select! {
                line = input.recv(), if !eof => {
                    let Some(line) = line else { eof = true; continue };
                    let (id, command) = protocol::decode(&line?);
                    let result = match command {
                        Ok(command) => self.execute(command).await,
                        Err(error) => Err(error),
                    };
                    match result {
                        Ok(result) => json!({"version":VERSION,"id":id,"result":result}),
                        Err(error) => json!({"version":VERSION,"id":id,"error":error}),
                    }
                }
                _ = self.jobs.changed() => json!({"version":VERSION,"event":"queue.changed","data":self.queue_snapshot()}),
                data = next_cards(&mut self.cards) => json!({"version":VERSION,"event":"thumbnails.changed","data":{"cards":data}}),
            };
            serde_json::to_writer(&mut output, &message)?;
            writeln!(output)?;
            output.flush()?;
        }
        Ok(())
    }

    // On EOF, drain final snapshots as well as outstanding media operations.
    fn finished(&self) -> bool {
        let jobs = self.jobs.borrow();
        !jobs.has_changed()
            && jobs.iter().all(|job| {
                matches!(
                    job.state,
                    DownloadState::Succeeded | DownloadState::Cancelled | DownloadState::Failed(_)
                )
            })
            && self.cards.as_ref().is_none_or(|rx| {
                let cards = rx.borrow();
                !cards.has_changed()
                    && cards.iter().all(|c| {
                        !matches!(
                            c.state,
                            booru_core::ThumbnailState::Queued
                                | booru_core::ThumbnailState::Loading
                        )
                    })
            })
    }
}

async fn next_cards(cards: &mut Option<watch::Receiver<Vec<ThumbnailCard>>>) -> Vec<Value> {
    let Some(rx) = cards else {
        return std::future::pending().await;
    };
    rx.changed()
        .await
        .expect("active site retains its thumbnail sender");
    rx.borrow_and_update().iter().map(protocol::card).collect()
}
