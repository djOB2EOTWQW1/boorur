use booru_core::{AppFacade, DownloadJob, DownloadState, JobId};
use tokio::sync::watch;

use super::text;

pub struct Queue {
    jobs: watch::Receiver<Vec<DownloadJob>>,
    cursor: usize,
    offset: usize,
}

impl Queue {
    pub fn new(app: &AppFacade) -> Self {
        Self {
            jobs: app.downloads(),
            cursor: 0,
            offset: 0,
        }
    }

    pub async fn changed(&mut self) {
        self.jobs.changed().await.expect("facade owns the queue");
    }

    pub fn active(&self) -> Vec<JobId> {
        self.jobs
            .borrow()
            .iter()
            .filter(|j| {
                !matches!(
                    j.state,
                    DownloadState::Succeeded | DownloadState::Cancelled | DownloadState::Failed(_)
                )
            })
            .map(|j| j.id)
            .collect()
    }

    pub fn select(&mut self, id: JobId) {
        if let Some(index) = self.jobs.borrow().iter().position(|j| j.id == id) {
            self.cursor = index;
        }
        self.offset = 0;
    }

    pub fn move_cursor(&mut self, up: bool) {
        super::move_cursor(&mut self.cursor, self.jobs.borrow().len(), up);
        self.offset = 0;
    }

    pub fn scroll(&mut self, left: bool) {
        if left {
            self.offset = self.offset.saturating_sub(12);
        } else if let Some(job) = self.jobs.borrow().get(self.cursor) {
            let limit = text::job_details(job)
                .iter()
                .map(|s| s.chars().count())
                .max()
                .unwrap_or(0);
            self.offset = (self.offset + 12).min(limit.saturating_sub(1));
        }
    }

    pub fn current(&self) -> Option<JobId> {
        self.jobs.borrow().get(self.cursor).map(|job| job.id)
    }

    pub fn lines(&self, rows: usize) -> Vec<String> {
        let jobs = self.jobs.borrow();
        let Some(job) = jobs.get(self.cursor) else {
            return vec![text::EMPTY_QUEUE.into()];
        };
        let mut lines = Vec::new();
        for index in super::viewport(self.cursor, rows, jobs.len(), 0) {
            lines.push(super::selected(
                index == self.cursor,
                text::job(&jobs[index]),
            ));
        }
        lines.extend(
            text::job_details(job)
                .iter()
                .map(|s| s.chars().skip(self.offset).collect::<String>()),
        );
        lines
    }
}
