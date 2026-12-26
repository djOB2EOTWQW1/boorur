//! A single viewing attempt. The caller can satisfy each step from memory.
use crate::Post;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewerQuality {
    #[default]
    OnDemand,
    SampleFirst,
    Original,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerStep {
    Preview,
    Sample,
    Original,
}

impl ViewerStep {
    pub fn url(self, post: &Post) -> Option<&str> {
        match self {
            Self::Preview => post
                .preview_url()
                .filter(|url| Some(url.trim()) != post.download_url().ok().map(str::trim)),
            Self::Sample => post.sample_url(),
            Self::Original => post.download_url().ok(),
        }
    }
}

pub struct ViewerRequest {
    lower: Option<ViewerStep>,
    available: bool,
    demand: bool,
}

impl ViewerRequest {
    pub fn new(post: &Post, quality: ViewerQuality) -> Self {
        use ViewerStep::*;
        let available = Original.url(post).is_some();
        let lower = if available && quality == ViewerQuality::Original {
            None
        } else if Sample.url(post).is_some() {
            Some(Sample)
        } else if !available || quality == ViewerQuality::OnDemand {
            Preview.url(post).map(|_| Preview)
        } else {
            None
        };
        Self {
            lower,
            available,
            demand: quality != ViewerQuality::OnDemand,
        }
    }

    pub fn request_original(&mut self) {
        if self.available {
            self.lower = None;
            self.demand = true;
        }
    }
}

impl Iterator for ViewerRequest {
    type Item = ViewerStep;
    fn next(&mut self) -> Option<Self::Item> {
        self.lower.take().or_else(|| {
            (self.demand && std::mem::take(&mut self.available)).then_some(ViewerStep::Original)
        })
    }
}
