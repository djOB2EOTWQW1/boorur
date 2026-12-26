use super::dto::{Error, Result};

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Field {
    Page,
    Image,
    Tags,
    Id,
}

pub(super) fn image(site: &str, raw: &str) -> Result<String> {
    let url = tauri::Url::parse(raw).map_err(|_| Error::Unavailable)?;
    let host = url.host_str().ok_or(Error::Unavailable)?;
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
        Err(Error::Unavailable)
    }
}

#[cfg(target_os = "linux")]
pub(super) fn write(text: &str) -> Result<()> {
    let display = gtk::gdk::Display::default().ok_or(Error::Unavailable)?;
    gtk::Clipboard::for_display(&display, &gtk::gdk::SELECTION_CLIPBOARD).set_text(text);
    Ok(())
}
#[cfg(not(target_os = "linux"))]
pub(super) fn write(_: &str) -> Result<()> {
    Err(Error::Unavailable)
}
