//! Shared construction inputs for both terminal clients.
use std::{path::PathBuf, sync::Arc};

use booru_core::{AppFacade, Provider, RatingSelection};

use crate::protocol::Error;

pub type OpenSite = dyn Fn(&str) -> Result<Arc<dyn Provider>, Error>;
pub type Start = fn() -> Result<Application, Box<dyn std::error::Error>>;

pub struct Application {
    pub facade: AppFacade,
    pub ratings: RatingSelection,
    pub open: Box<OpenSite>,
    pub downloads_dir: PathBuf,
}

impl Application {
    pub fn new(
        facade: AppFacade,
        ratings: RatingSelection,
        open: impl Fn(&str) -> Result<Arc<dyn Provider>, Error> + 'static,
        downloads_dir: PathBuf,
    ) -> Self {
        Self {
            facade,
            ratings,
            open: Box::new(open),
            downloads_dir,
        }
    }
}
