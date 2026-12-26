use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use crate::{Post, PostId, Tag};

/// Must return quickly and must not call back into the queue.
pub type DownloadClock = Arc<dyn Fn() -> Result<DownloadDate, DownloadPlanError> + Send + Sync>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DownloadQuality {
    #[default]
    Original,
    Sample,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadDate {
    year: u16,
    month: u8,
    day: u8,
}

impl DownloadDate {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, DownloadPlanError> {
        let days = match month {
            4 | 6 | 9 | 11 => 30,
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if !(1..=9999).contains(&year) || !(1..=days).contains(&day) {
            return Err(DownloadPlanError::LocalDateUnavailable);
        }
        Ok(Self { year, month, day })
    }
}

impl std::fmt::Display for DownloadDate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{:02}.{:02}.{:04}",
            self.day, self.month, self.year
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DownloadPlanError {
    #[error("the original link is unavailable")]
    MissingOriginal,
    #[error("neither a separate sample nor an original link is available")]
    MissingSampleAndOriginal,
    #[error("invalid download path template")]
    InvalidTemplate,
    #[error("choose an absolute download directory")]
    DirectoryRequired,
    #[error("could not determine the local calendar date")]
    LocalDateUnavailable,
    #[error("this download store does not support planned destinations")]
    UnsupportedDestination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRoot {
    base: PathBuf,
    pictures: bool,
}

impl DownloadRoot {
    pub fn directory(&self) -> PathBuf {
        if self.pictures {
            self.base.join("boorur")
        } else {
            self.base.clone()
        }
    }

    pub fn manual(base: PathBuf) -> Result<Self, DownloadPlanError> {
        if !base.is_absolute() || base.components().any(|c| c == Component::ParentDir) {
            return Err(DownloadPlanError::DirectoryRequired);
        }
        Ok(Self {
            base,
            pictures: false,
        })
    }

    pub fn pictures(base: PathBuf) -> Result<Self, DownloadPlanError> {
        Ok(Self {
            pictures: true,
            ..Self::manual(base)?
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Site,
    Date,
    Query,
    Id,
}

fn parse_component(text: &str) -> Result<Vec<Piece>, DownloadPlanError> {
    if text.is_empty() || matches!(text, "." | "..") {
        return Err(DownloadPlanError::InvalidTemplate);
    }
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find('{').unwrap_or(rest.len());
        let literal = &rest[..end];
        if literal.chars().any(|ch| ch == '}' || forbidden(ch)) {
            return Err(DownloadPlanError::InvalidTemplate);
        }
        if !literal.is_empty() {
            pieces.push(Piece::Text(literal.to_owned()));
        }
        rest = &rest[end..];
        if let Some(token) = rest.strip_prefix('{') {
            let (field, remaining) = token
                .split_once('}')
                .ok_or(DownloadPlanError::InvalidTemplate)?;
            pieces.push(match field {
                "site" => Piece::Site,
                "date" => Piece::Date,
                "query" => Piece::Query,
                "id" => Piece::Id,
                _ => return Err(DownloadPlanError::InvalidTemplate),
            });
            rest = remaining;
        }
    }
    Ok(pieces)
}

fn forbidden(ch: char) -> bool {
    ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

fn safe_component(text: &str) -> String {
    // Leave room for the extension and the collision suffix on supported filesystems.
    let mut name = String::new();
    for ch in text.chars() {
        if name.len() + ch.len_utf8() > 180 {
            break;
        }
        name.push(if forbidden(ch) { '_' } else { ch });
    }
    let trimmed = name.trim_matches([' ', '.']);
    let device = trimmed
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        device.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTemplate {
    folders: Vec<Vec<Piece>>,
    filename: Vec<Piece>,
}

impl DownloadTemplate {
    /// Each format describes one component. The media extension is supplied separately.
    pub fn new(folders: &[&str], filename: &str) -> Result<Self, DownloadPlanError> {
        Ok(Self {
            folders: folders
                .iter()
                .map(|value| parse_component(value))
                .collect::<Result<_, _>>()?,
            filename: parse_component(filename)?,
        })
    }

    pub fn flat() -> Self {
        Self {
            folders: vec![],
            filename: vec![Piece::Id],
        }
    }

    pub fn by_site() -> Self {
        Self {
            folders: vec![vec![Piece::Site]],
            ..Self::flat()
        }
    }

    pub fn by_site_and_date() -> Self {
        Self {
            folders: vec![vec![Piece::Site], vec![Piece::Date]],
            ..Self::flat()
        }
    }

    fn needs_date(&self) -> bool {
        self.folders
            .iter()
            .flatten()
            .chain(&self.filename)
            .any(|p| matches!(p, Piece::Date))
    }

    fn uses_query(&self) -> bool {
        self.folders
            .iter()
            .flatten()
            .chain(&self.filename)
            .any(|p| matches!(p, Piece::Query))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOptions {
    pub root: DownloadRoot,
    pub quality: DownloadQuality,
    pub template: DownloadTemplate,
}

/// Preview before the job chooses the final free filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadPreview {
    pub path: PathBuf,
    pub quality: DownloadQuality,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadDestination {
    root: DownloadRoot,
    folders: PathBuf,
    stem: String,
}

impl DownloadDestination {
    pub fn base(&self) -> &Path {
        &self.root.base
    }

    pub fn uses_system_pictures(&self) -> bool {
        self.root.pictures
    }

    pub fn folders(&self) -> &Path {
        &self.folders
    }

    pub fn stem(&self) -> &str {
        &self.stem
    }

    pub fn path(&self, extension: &str) -> PathBuf {
        let extension = if (1..=10).contains(&extension.len())
            && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            extension.to_ascii_lowercase()
        } else {
            "bin".to_owned()
        };
        self.root
            .base
            .join(&self.folders)
            .join(format!("{}.{extension}", self.stem))
    }
}

impl DownloadOptions {
    pub fn preview(
        &self,
        post: &Post,
        query: Option<&[Tag]>,
        date: Option<DownloadDate>,
    ) -> Result<DownloadPreview, DownloadPlanError> {
        let (quality, url) = self.rendition(post)?;
        let destination = self.destination(&post.id, query, || {
            date.ok_or(DownloadPlanError::LocalDateUnavailable)
        })?;
        // The source supplies and the store validates the actual extension when writing.
        let path = url.split(['?', '#']).next().unwrap_or_default();
        let path = if let Some((_, rest)) = path.split_once("://") {
            rest.split_once('/').map_or("", |(_, path)| path)
        } else {
            path
        };
        let extension = path
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .filter(|(stem, _)| !stem.is_empty())
            .map_or("bin", |(_, ext)| ext);
        Ok(DownloadPreview {
            path: destination.path(extension),
            quality,
        })
    }

    pub(crate) fn rendition<'a>(
        &self,
        post: &'a Post,
    ) -> Result<(DownloadQuality, &'a str), DownloadPlanError> {
        if self.quality == DownloadQuality::Sample
            && let Some(url) = post.sample_url()
        {
            return Ok((DownloadQuality::Sample, url));
        }
        let url = post.download_url().map_err(|_| match self.quality {
            DownloadQuality::Original => DownloadPlanError::MissingOriginal,
            DownloadQuality::Sample => DownloadPlanError::MissingSampleAndOriginal,
        })?;
        Ok((DownloadQuality::Original, url))
    }

    pub(crate) fn destination(
        &self,
        post: &PostId,
        query: Option<&[Tag]>,
        clock: impl FnOnce() -> Result<DownloadDate, DownloadPlanError>,
    ) -> Result<DownloadDestination, DownloadPlanError> {
        let date = if self.template.needs_date() {
            clock()?.to_string()
        } else {
            String::new()
        };
        let query = if self.template.uses_query() {
            match query {
                Some([]) => "No tags".to_owned(),
                Some(tags) => tags.iter().map(Tag::as_str).collect::<Vec<_>>().join(" "),
                None => String::new(),
            }
        } else {
            String::new()
        };
        let id = post.number.to_string();
        let render = |pieces: &[Piece]| {
            let mut value = String::new();
            for piece in pieces {
                value.push_str(match piece {
                    Piece::Text(literal) => literal,
                    Piece::Site => post.site.as_str(),
                    Piece::Date => &date,
                    Piece::Query => &query,
                    Piece::Id => &id,
                });
            }
            safe_component(&value)
        };
        let mut folders = PathBuf::new();
        if self.root.pictures {
            folders.push("boorur");
        }
        folders.extend(
            self.template
                .folders
                .iter()
                .map(|pieces| render(pieces))
                .filter(|folder| !folder.is_empty()),
        );
        let mut stem = render(&self.template.filename);
        if stem.is_empty() {
            stem = id;
        }
        Ok(DownloadDestination {
            root: self.root.clone(),
            folders,
            stem,
        })
    }
}
