use super::dto::{Error, Result};

#[cfg(windows)]
mod windows;

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Field {
    Page,
    Image,
    Tags,
    Id,
}

pub(super) fn post(post: &booru_core::Post, field: Field) -> Result<String> {
    match field {
        Field::Page => super::open::Page::post(&post.id).map(|page| page.url()),
        Field::Image => image(
            post.id.site.as_str(),
            post.download_url().map_err(|_| Error::MissingOriginalUrl)?,
        ),
        Field::Tags => Ok(post
            .tags
            .iter()
            .map(|tag| tag.as_str())
            .collect::<Vec<_>>()
            .join(" ")),
        Field::Id => Ok(post.id.number.to_string()),
    }
}

pub(super) fn image(site: &str, raw: &str) -> Result<String> {
    let url = tauri::Url::parse(raw).map_err(|_| Error::ClipboardFailed)?;
    let host = url.host_str().ok_or(Error::ClipboardFailed)?;
    let trusted = match site {
        "danbooru" => matches!(host, "cdn.donmai.us" | "danbooru.donmai.us"),
        "yande.re" => matches!(host, "yande.re" | "files.yande.re" | "assets.yande.re"),
        "gelbooru" => host == "gelbooru.com" || host.ends_with(".gelbooru.com"),
        _ => false,
    };
    if trusted
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.as_str() == raw
    {
        Ok(url.to_string())
    } else {
        Err(Error::ClipboardFailed)
    }
}

pub(super) fn write(window: &tauri::WebviewWindow, text: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let _ = window;
        let display = gtk::gdk::Display::default().ok_or(Error::ClipboardFailed)?;
        gtk::Clipboard::for_display(&display, &gtk::gdk::SELECTION_CLIPBOARD).set_text(text);
        Ok(())
    }
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|_| Error::ClipboardFailed)?;
        windows::write(owner.0, text)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (window, text);
        Err(Error::Unavailable)
    }
}

pub(super) fn validate(text: &str) -> Result<()> {
    if text.is_empty() {
        Err(Error::ClipboardEmpty)
    } else if text.contains('\0') {
        Err(Error::ClipboardFailed)
    } else {
        Ok(())
    }
}
