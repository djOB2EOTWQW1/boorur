//! Auxiliary clients are bound to a native label and a single connection.
use super::dto::{Error, Event, Result};
use tauri::ipc::Channel;

#[derive(Default)]
pub(super) struct Windows {
    serial: u64,
    settings: Option<(String, Channel<Event>)>,
    viewer: Option<(String, Channel<Event>)>,
}

impl Windows {
    fn slot(&mut self, label: &str) -> Result<&mut Option<(String, Channel<Event>)>> {
        match label {
            "settings" => Ok(&mut self.settings),
            "viewer" => Ok(&mut self.viewer),
            _ => Err(Error::AccessDenied),
        }
    }
    pub fn attach(&mut self, label: &str, events: Channel<Event>) -> Result<String> {
        self.serial += 1;
        let id = format!("{label}-{}", self.serial);
        self.detach(label);
        *self.slot(label)? = Some((id.clone(), events));
        Ok(id)
    }
    pub fn check(&mut self, label: &str, client: &str) -> Result<()> {
        if self
            .slot(label)?
            .as_ref()
            .is_some_and(|(id, _)| id == client)
        {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }
    pub fn detach(&mut self, label: &str) {
        if let Ok(slot) = self.slot(label)
            && let Some((_, events)) = slot.take()
        {
            let _ = events.send(Event::Disconnected);
        }
    }
}
