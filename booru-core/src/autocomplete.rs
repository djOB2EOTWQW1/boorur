use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::{Provider, ProviderError, Tag, TagSuggestion};

const DEFAULT_LIMIT: NonZeroU32 = NonZeroU32::new(10).unwrap();
const MAX_LIMIT: NonZeroU32 = NonZeroU32::new(20).unwrap();
const DEBOUNCE: Duration = Duration::from_millis(250);
const TTL: Duration = Duration::from_secs(300);
const CAPACITY: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutocompleteState {
    Pending,
    Ready(Result<Vec<TagSuggestion>, ProviderError>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    prefix: Tag,
    limit: NonZeroU32,
}

struct Entry {
    key: Key,
    suggestions: Vec<TagSuggestion>,
    received: Instant,
}

struct State {
    output: watch::Sender<AutocompleteState>,
    current: Option<Key>,
    timer: Option<JoinHandle<()>>,
    requests: HashMap<Key, JoinHandle<()>>,
    cache: VecDeque<Entry>, // Least recently used first.
    cooldown: Option<(Instant, Duration)>,
}

impl State {
    fn publish(&self, result: Result<Vec<TagSuggestion>, ProviderError>) {
        self.output.send_replace(AutocompleteState::Ready(result));
    }

    fn select(&mut self, key: Option<Key>) {
        if self.current != key {
            self.cancel_timer();
            self.current = key;
        }
    }

    fn cancel_timer(&mut self) {
        if let Some(task) = self.timer.take() {
            task.abort();
        }
    }

    fn cached(&mut self, key: &Key) -> Option<Vec<TagSuggestion>> {
        let index = self.cache.iter().position(|entry| &entry.key == key)?;
        let entry = self.cache.remove(index).unwrap();
        if entry.received.elapsed() >= TTL {
            return None;
        }
        let suggestions = entry.suggestions.clone();
        self.cache.push_back(entry);
        Some(suggestions)
    }

    fn remaining_cooldown(&self) -> Duration {
        self.cooldown.map_or(Duration::ZERO, |(start, duration)| {
            duration.saturating_sub(start.elapsed())
        })
    }

    fn blocked(&self) -> Option<ProviderError> {
        let remaining = self.remaining_cooldown();
        (!remaining.is_zero()).then_some(ProviderError::RateLimited {
            retry_after: Some(remaining),
        })
    }

    fn finish(&mut self, key: Key, result: Result<Vec<TagSuggestion>, ProviderError>) {
        self.requests.remove(&key);
        match &result {
            Ok(suggestions) => {
                self.cache.retain(|entry| entry.received.elapsed() < TTL);
                if self.cache.len() == CAPACITY {
                    self.cache.pop_front();
                }
                self.cache.push_back(Entry {
                    key: key.clone(),
                    suggestions: suggestions.clone(),
                    received: Instant::now(),
                });
            }
            Err(ProviderError::RateLimited {
                retry_after: Some(delay),
            }) => {
                if *delay > self.remaining_cooldown() {
                    self.cooldown = Some((Instant::now(), *delay));
                }
            }
            Err(_) => {}
        }
        if self.current.as_ref() == Some(&key) {
            self.publish(result);
        }
    }
}

/// One input field bound to one provider session. Create a fresh instance when
/// switching sites or accounts. Dropping the session cancels its pending work.
pub struct AutocompleteSession {
    provider: Arc<dyn Provider>,
    state: Arc<Mutex<State>>,
}

impl AutocompleteSession {
    pub fn new(provider: Arc<dyn Provider>) -> Self {
        Self {
            provider,
            state: Arc::new(Mutex::new(State {
                output: watch::Sender::new(AutocompleteState::Ready(Ok(vec![]))),
                current: None,
                timer: None,
                requests: HashMap::new(),
                cache: VecDeque::new(),
                cooldown: None,
            })),
        }
    }

    /// The receiver always holds the latest state, including synchronous cache hits.
    /// Read its initial value, then use changed() and borrow_and_update() for updates.
    /// Release borrowed values before updating the input or waiting for more changes.
    pub fn subscribe(&self) -> watch::Receiver<AutocompleteState> {
        self.state.lock().unwrap().output.subscribe()
    }

    /// Submit the current tag prefix from a Tokio runtime with time enabled.
    /// None selects ten suggestions before applying the application and site caps.
    pub fn set_input(&mut self, prefix: &str, limit: Option<NonZeroU32>) {
        let mut state = self.state.lock().unwrap();
        let prefix = Tag::new(prefix)
            .ok()
            .filter(|tag| tag.as_str().chars().nth(1).is_some());
        let Some(prefix) = prefix else {
            state.select(None);
            state.publish(Ok(vec![]));
            return;
        };
        let caps = self.provider.capabilities();
        let limit = limit
            .unwrap_or(DEFAULT_LIMIT)
            .min(MAX_LIMIT)
            .min(caps.max_suggestions.unwrap_or(MAX_LIMIT));
        if let Err(error) = caps.validate_suggestions(limit) {
            state.select(None);
            state.publish(Err(error));
            return;
        }
        let key = Key { prefix, limit };
        state.select(Some(key.clone()));
        if let Some(suggestions) = state.cached(&key) {
            state.publish(Ok(suggestions));
            return;
        }
        if state.requests.contains_key(&key) {
            if *state.output.borrow() != AutocompleteState::Pending {
                state.output.send_replace(AutocompleteState::Pending);
            }
            return;
        }
        if let Some(error) = state.blocked() {
            state.cancel_timer();
            state.publish(Err(error));
            return;
        }
        if state.timer.is_none() {
            state.output.send_replace(AutocompleteState::Pending);
            let deadline = Instant::now() + DEBOUNCE;
            state.timer = Some(tokio::spawn(fetch_after(
                deadline,
                key,
                self.provider.clone(),
                self.state.clone(),
            )));
        }
    }
}

async fn fetch_after(
    deadline: Instant,
    key: Key,
    provider: Arc<dyn Provider>,
    shared: Arc<Mutex<State>>,
) {
    sleep_until(deadline).await;
    {
        let mut state = shared.lock().unwrap();
        // An aborted timer may already be awake and waiting for this lock.
        if state.timer.as_ref().map(JoinHandle::id) != Some(tokio::task::id()) {
            return;
        }
        let task = state.timer.take().unwrap();
        if let Some(error) = state.blocked() {
            state.publish(Err(error));
            return;
        }
        state.requests.insert(key.clone(), task);
    }
    let result = provider.suggest_tags(key.prefix.as_str(), key.limit).await;
    shared.lock().unwrap().finish(key, result);
}

impl Drop for AutocompleteSession {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.cancel_timer();
        for (_, task) in state.requests.drain() {
            task.abort();
        }
    }
}
