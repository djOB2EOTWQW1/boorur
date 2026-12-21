//! Auxiliary clients are bound to a native label and a single connection.
use super::dto::{Error, Event, Result};
use tauri::ipc::Channel;

#[derive(Default)]
pub(super) struct Windows {
    serial: u64,
    grant: Option<(String, String)>,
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
    pub fn owner(&mut self, label: &str) -> Option<&str> {
        self.slot(label)
            .ok()?
            .as_ref()
            .map(|(owner, _)| owner.as_str())
    }

    pub fn send_settings(&self, event: Event) {
        if let Some((_, channel)) = &self.settings {
            let _ = channel.send(event);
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
    pub fn grant(&mut self, selection: String) -> Result<()> {
        if self.viewer.is_none() {
            return Err(Error::Stale);
        }
        self.revoke();
        self.serial += 1;
        self.grant = Some((self.serial.to_string(), selection));
        Ok(())
    }
    pub fn view(&self) -> Result<&(String, String)> {
        self.grant.as_ref().ok_or(Error::AccessDenied)
    }
    pub fn revoke(&mut self) {
        if let Some((grant, _)) = self.grant.take()
            && let Some((_, channel)) = &self.viewer
        {
            let _ = channel.send(Event::Revoked { grant });
        }
    }
    pub fn detach(&mut self, label: &str) {
        if label == "viewer" {
            self.revoke();
        }
        if let Ok(slot) = self.slot(label)
            && let Some((_, events)) = slot.take()
        {
            let _ = events.send(Event::Disconnected);
        }
    }
}
