mod queue;
mod search;
mod terminal;
mod text;

use std::{io, ops::Range};

use booru_core::RatingSelection;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::application::{Application, Start};
use queue::Queue;
use search::Search;
use terminal::Terminal;

const SITES: [&str; 3] = ["yande.re", "danbooru", "gelbooru"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Search,
    Queue,
    Ratings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    None,
    Confirm,
    Draining,
    Done,
}

struct Ui {
    app: Application,
    site: usize,
    screen: Screen,
    search: Search,
    queue: Queue,
    notice: String,
    exit: Exit,
    size: (u16, u16),
}

fn selected(current: bool, label: String) -> String {
    format!("{} {label}", if current { ">" } else { " " })
}

fn move_cursor(index: &mut usize, count: usize, up: bool) {
    *index = if up {
        index.saturating_sub(1)
    } else {
        (*index + 1).min(count.saturating_sub(1))
    };
}

fn viewport(cursor: usize, rows: usize, count: usize, previous: usize) -> Range<usize> {
    if rows == 0 {
        return 0..0;
    }
    let start = previous
        .clamp((cursor + 1).saturating_sub(rows), cursor)
        .min(count.saturating_sub(rows));
    start..(start + rows).min(count)
}

impl Ui {
    fn new(mut app: Application) -> Result<Self, Box<dyn std::error::Error>> {
        let provider = (app.open)(SITES[0])?;
        let search = Search::new(app.facade.open_site(provider));
        let queue = Queue::new(&app.facade);
        Ok(Self {
            app,
            site: 0,
            screen: Screen::Search,
            search,
            queue,
            notice: String::new(),
            exit: Exit::None,
            size: crossterm::terminal::size()?,
        })
    }

    fn result_rows(&self) -> usize {
        usize::from(self.size.1.saturating_sub(7))
    }

    fn switch_site(&mut self) {
        let mut next = (self.site + 1) % SITES.len();
        // Keep cycling possible when Gelbooru has no usable account.
        let mut skipped = None;
        let mut provider = (self.app.open)(SITES[next]);
        if SITES[next] == "gelbooru"
            && let Err(error) = &provider
        {
            skipped = Some(error.to_string());
            next = 0;
            provider = (self.app.open)(SITES[next]);
        }
        match provider {
            Ok(provider) => {
                self.notice = skipped.unwrap_or_default();
                self.site = next;
                self.screen = Screen::Search;
                self.search = Search::new(self.app.facade.open_site(provider));
            }
            Err(error) => self.notice = error.to_string(),
        }
    }

    fn search_key(&mut self, key: KeyCode) {
        let rows = self.result_rows();
        let site = self.app.facade.site().unwrap();
        match key {
            KeyCode::Enter | KeyCode::PageUp | KeyCode::PageDown => {
                let delta = match key {
                    KeyCode::PageUp => -1,
                    KeyCode::PageDown => 1,
                    _ => 0,
                };
                if let Err(e) = self.search.submit(site, &self.app.ratings, rows, delta) {
                    self.notice = e;
                }
            }
            KeyCode::Up | KeyCode::Down => self.search.move_cursor(key == KeyCode::Up),
            KeyCode::Tab if self.search.editing => self.search.accept(site),
            KeyCode::Backspace if self.search.editing => {
                self.search.tags.pop();
                self.search.edit(site);
            }
            KeyCode::Char(ch) if self.search.editing && !ch.is_control() => {
                self.search.tags.push(ch);
                self.search.edit(site);
            }
            KeyCode::Char('/') => self.search.editing = true,
            KeyCode::Char('d' | 'D') => {
                if let Some(post) = self
                    .search
                    .page
                    .as_ref()
                    .and_then(|p| p.posts.get(self.search.cursor))
                {
                    if post.post().download_url().is_ok() {
                        self.queue.select(self.app.facade.enqueue(post));
                        self.notice = text::ADDED.into();
                    } else {
                        self.notice = text::ORIGINAL_MISSING.into();
                    }
                }
            }
            _ => {}
        }
    }

    fn queue_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Up | KeyCode::Down => self.queue.move_cursor(key == KeyCode::Up),
            KeyCode::Left | KeyCode::Right => self.queue.scroll(key == KeyCode::Left),
            KeyCode::Char('c' | 'C') => {
                if let Some(id) = self.queue.current() {
                    self.notice = text::cancel(self.app.facade.cancel(id)).into();
                }
            }
            KeyCode::Char('r' | 'R') => {
                if let Some(id) = self.queue.current() {
                    self.notice = self
                        .app
                        .facade
                        .retry(id)
                        .map(|()| text::RETRY.into())
                        .unwrap_or_else(|e| e.to_string());
                }
            }
            _ => {}
        }
    }

    fn rating_key(&mut self, key: KeyCode) {
        let selection = match key {
            KeyCode::Enter | KeyCode::Esc => {
                self.screen = Screen::Search;
                return;
            }
            KeyCode::Char('0') => RatingSelection::Default,
            KeyCode::Char(ch @ '1'..='5') => {
                let rating = text::RATINGS[(ch as u8 - b'1') as usize].0;
                let mut set: std::collections::BTreeSet<_> = text::RATINGS
                    .iter()
                    .map(|(r, _)| *r)
                    .filter(|r| self.app.ratings.allows(*r))
                    .collect();
                if !set.remove(&rating) {
                    set.insert(rating);
                }
                RatingSelection::Explicit(set)
            }
            _ => return,
        };
        if self.app.ratings != selection {
            self.app.ratings = selection;
            self.search.clear(self.app.facade.site().unwrap());
        }
    }

    fn cancel_active(&self) {
        for id in self.queue.active() {
            self.app.facade.cancel(id);
        }
    }

    fn key(&mut self, event: KeyEvent) {
        if event.kind == KeyEventKind::Release {
            return;
        }
        let key = event.code;
        if self.exit == Exit::Confirm {
            match key {
                KeyCode::Esc => self.exit = Exit::None,
                KeyCode::Char('x' | 'X') => {
                    self.cancel_active();
                    self.exit = Exit::Draining;
                }
                _ => {}
            }
            return;
        }
        if self.exit != Exit::None {
            return;
        }
        if key == KeyCode::F(10)
            || (key == KeyCode::Char('c') && event.modifiers.contains(KeyModifiers::CONTROL))
        {
            self.exit = if self.queue.active().is_empty() {
                Exit::Done
            } else {
                Exit::Confirm
            };
            return;
        }
        self.notice.clear();
        match key {
            KeyCode::F(2) => self.switch_site(),
            KeyCode::F(3) => self.screen = Screen::Ratings,
            KeyCode::F(4) => {
                self.screen = if self.screen == Screen::Queue {
                    Screen::Search
                } else {
                    Screen::Queue
                }
            }
            _ => match self.screen {
                Screen::Search => self.search_key(key),
                Screen::Queue => self.queue_key(key),
                Screen::Ratings => self.rating_key(key),
            },
        }
    }

    fn draw(&mut self, terminal: &mut Terminal) -> io::Result<()> {
        let rows = self.result_rows();
        self.search.viewport(
            self.app.facade.site().unwrap(),
            if self.screen == Screen::Search && self.exit == Exit::None {
                rows
            } else {
                0
            },
        );
        let lines = match self.exit {
            Exit::Confirm => vec![text::EXIT_KEYS.into()],
            Exit::Draining => vec![text::DRAINING.into()],
            _ if rows == 0 => vec![text::SMALL.into(), text::GLOBAL.into()],
            _ => {
                let (title, help, body) = match self.screen {
                    Screen::Search => (
                        text::title(SITES[self.site], &self.app.ratings),
                        if self.search.editing {
                            text::INPUT
                        } else {
                            text::RESULTS
                        },
                        self.search.lines(),
                    ),
                    Screen::Queue => (text::QUEUE.into(), text::QUEUE_KEYS, self.queue.lines(rows)),
                    Screen::Ratings => (
                        text::ratings(&self.app.ratings),
                        text::RATING_KEYS,
                        text::RATINGS
                            .iter()
                            .enumerate()
                            .map(|(i, (r, name))| {
                                format!(
                                    "{} [{}] {name}",
                                    i + 1,
                                    if self.app.ratings.allows(*r) {
                                        "x"
                                    } else {
                                        " "
                                    }
                                )
                            })
                            .collect(),
                    ),
                };
                let mut lines = vec![title, text::GLOBAL.into(), help.into(), self.notice.clone()];
                lines.extend(body);
                lines
            }
        };
        terminal.draw(lines, self.size)
    }

    async fn interact(&mut self, terminal: &mut Terminal) -> io::Result<()> {
        let mut input = terminal::events();
        loop {
            if self.exit == Exit::Done
                || self.exit == Exit::Draining && self.queue.active().is_empty()
            {
                return Ok(());
            }
            self.draw(terminal)?;
            tokio::select! {
                event = input.recv() => match event.ok_or_else(|| io::Error::other(text::INPUT_CLOSED))?? {
                    Event::Key(event) => self.key(event),
                    Event::Resize(w,h) => self.size = (w,h),
                    _ => {}
                },
                () = self.search.changed(self.app.facade.site().unwrap(), &mut self.notice) => {},
                () = self.queue.changed() => {},
            }
        }
    }
}

#[tokio::main(flavor = "current_thread")]
pub async fn run(start: Start) -> Result<(), Box<dyn std::error::Error>> {
    let mut term = Terminal::enter()?;
    let mut ui = Ui::new(start()?)?;
    let result = ui.interact(&mut term).await;
    drop(term);
    if result.is_err() {
        ui.cancel_active();
        while !ui.queue.active().is_empty() {
            ui.queue.changed().await;
        }
    }
    Ok(result?)
}
