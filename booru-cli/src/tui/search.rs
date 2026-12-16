use std::{num::NonZeroU32, ops::Range};

use booru_core::{
    AutocompleteState, PageRequest, ProviderError, RatingSelection, SearchPage, SearchQuery,
    SiteSession, Tag, ThumbnailCard,
};
use tokio::{sync::watch, task::JoinHandle};

use super::text;

pub struct Search {
    pub tags: String,
    pub editing: bool,
    pub cursor: usize,
    pub page: Option<SearchPage>,
    number: u32,
    size: NonZeroU32,
    pending: Option<(PageRequest, JoinHandle<Result<SearchPage, ProviderError>>)>,
    suggestion: usize,
    suggestions: watch::Receiver<AutocompleteState>,
    cards: watch::Receiver<Vec<ThumbnailCard>>,
    visible: Range<usize>,
}

impl Search {
    pub fn new(site: &SiteSession) -> Self {
        Self {
            tags: String::new(),
            editing: true,
            cursor: 0,
            page: None,
            number: 1,
            size: NonZeroU32::MIN,
            pending: None,
            suggestion: 0,
            suggestions: site.suggestions(),
            cards: site.thumbnails(),
            visible: 0..0,
        }
    }

    pub fn clear(&mut self, site: &mut SiteSession) {
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
        site.set_visible(&[]);
        self.page = None;
        self.visible = 0..0;
        self.cursor = 0;
        self.number = 1;
    }

    pub fn edit(&mut self, site: &mut SiteSession) {
        self.clear(site);
        self.suggestion = 0;
        let prefix = self.tags.rsplit(char::is_whitespace).next().unwrap_or("");
        site.set_input(prefix, None);
    }

    pub fn move_cursor(&mut self, up: bool) {
        if self.editing {
            let state = self.suggestions.borrow();
            if let AutocompleteState::Ready(Ok(items)) = &*state {
                super::move_cursor(&mut self.suggestion, items.len(), up);
            }
        } else if let Some(page) = &self.page {
            super::move_cursor(&mut self.cursor, page.posts.len(), up);
        }
    }

    pub fn accept(&mut self, site: &mut SiteSession) {
        let state = self.suggestions.borrow();
        let AutocompleteState::Ready(Ok(items)) = &*state else {
            return;
        };
        let Some(item) = items.get(self.suggestion) else {
            return;
        };
        let prefix = self.tags.rsplit(char::is_whitespace).next().unwrap_or("");
        self.tags.truncate(self.tags.len() - prefix.len());
        self.tags.push_str(item.name.as_str());
        self.tags.push(' ');
        drop(state);
        self.edit(site);
    }

    pub fn submit(
        &mut self,
        site: &SiteSession,
        ratings: &RatingSelection,
        rows: usize,
        delta: i32,
    ) -> Result<(), String> {
        let number = match delta {
            -1 if self.number > 1 => self.number - 1,
            1 if self.page.as_ref().is_some_and(|p| p.has_next) => self.number.saturating_add(1),
            0 => 1,
            _ => return Ok(()),
        };
        let tags = self
            .tags
            .split_whitespace()
            .map(Tag::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let size = if delta == 0 {
            NonZeroU32::new(rows.clamp(1, 20) as u32).unwrap()
        } else {
            self.size
        };
        let request = PageRequest {
            number: NonZeroU32::new(number).unwrap(),
            size,
        };
        let query = SearchQuery {
            tags,
            ratings: ratings.clone(),
        };
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
        self.pending = Some((request, tokio::spawn(site.search(&query, request))));
        self.editing = false;
        Ok(())
    }

    pub async fn changed(&mut self, site: &mut SiteSession, notice: &mut String) {
        let page = async {
            match &mut self.pending {
                Some((request, task)) => (*request, task.await),
                None => std::future::pending().await,
            }
        };
        let (request, result) = tokio::select! {
            result = page => result,
            _ = self.suggestions.changed() => return,
            _ = self.cards.changed() => return,
        };
        self.pending = None;
        match result
            .map_err(|e| e.to_string())
            .and_then(|p| p.map_err(|e| e.to_string()))
        {
            Ok(page) => {
                self.clear(site);
                self.page = Some(page);
                self.number = request.number.get();
                self.size = request.size;
            }
            Err(error) => *notice = error,
        }
    }

    pub fn viewport(&mut self, site: &mut SiteSession, rows: usize) {
        let posts = self
            .page
            .as_ref()
            .map(|p| p.posts.as_slice())
            .unwrap_or_default();
        let range = super::viewport(self.cursor, rows, posts.len(), self.visible.start);
        if self.visible != range {
            site.set_visible(&posts[range.clone()]);
            self.visible = range;
        }
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![
            text::input(&self.tags),
            text::suggestion(&self.suggestions.borrow(), self.suggestion),
        ];
        let Some(page) = &self.page else {
            lines.push(
                if self.pending.is_some() {
                    text::SEARCHING
                } else {
                    text::IDLE
                }
                .into(),
            );
            return lines;
        };
        lines.push(if self.pending.is_some() {
            text::SEARCHING.into()
        } else {
            text::page(self.number, page.skipped.len(), page.has_next)
        });
        let cards = self.cards.borrow();
        if page.posts.is_empty() {
            lines.push(text::EMPTY.into());
        }
        for index in self.visible.clone() {
            let post = page.posts[index].post();
            let card = cards.iter().find(|c| c.post == post.id);
            lines.push(super::selected(
                index == self.cursor,
                text::post(post, card),
            ));
        }
        lines
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
    }
}
