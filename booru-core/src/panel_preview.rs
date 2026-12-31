use crate::{MediaKind, Post, ViewerStep};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelPreviewQuality {
    Thumbnail,
    #[default]
    Sample,
    Original,
}

impl PanelPreviewQuality {
    /// Larger renditions to try before falling back to the existing thumbnail.
    pub fn renditions(self, post: &Post) -> impl Iterator<Item = (ViewerStep, &str)> {
        let original = ViewerStep::Original
            .url(post)
            .filter(|url| Some(url.trim()) != post.preview_url().map(str::trim))
            .filter(|_| self == Self::Original && post.media.kind != Some(MediaKind::Video));
        let sample = ViewerStep::Sample
            .url(post)
            .filter(|_| self != Self::Thumbnail);
        [
            (ViewerStep::Original, original),
            (ViewerStep::Sample, sample),
        ]
        .into_iter()
        .filter_map(|(step, url)| url.map(|url| (step, url)))
    }
}
