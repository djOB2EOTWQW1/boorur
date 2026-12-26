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

    /// Transferring a decoded rendition between surfaces needs no new read.
    pub fn reuse(&mut self, step: ViewerStep) {
        if step == ViewerStep::Original {
            self.available = false;
            self.lower = None;
        } else if self.lower == Some(step) {
            self.lower = None;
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

pub struct ViewerImage {
    pub bytes: Vec<u8>,
    pub mime: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    #[error("image exceeds viewer limit")]
    TooLarge,
    #[error("missing or incomplete image")]
    Invalid,
    #[error(transparent)]
    Source(#[from] crate::OriginalError),
}

impl ViewerStep {
    pub async fn read(
        self,
        mut body: Box<dyn crate::OriginalBody>,
    ) -> Result<ViewerImage, ViewerError> {
        let limit = if self == Self::Original {
            16 << 20
        } else {
            8 << 20
        };
        let length = body.content_length();
        if length.is_some_and(|len| len > limit as u64) {
            return Err(ViewerError::TooLarge);
        }
        let mime = body.content_type().map(str::to_owned);
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next_chunk().await? {
            if chunk.len() > limit - bytes.len() {
                return Err(ViewerError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.is_empty() || length.is_some_and(|len| len != bytes.len() as u64) {
            return Err(ViewerError::Invalid);
        }
        Ok(ViewerImage { bytes, mime })
    }
}
