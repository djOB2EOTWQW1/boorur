use super::RATINGS;
use booru_core::{PageRequest, SearchQuery};
use reqwest::Url;
use std::num::NonZeroU32;

pub(super) fn endpoint() -> Url {
    Url::parse("https://gelbooru.com/index.php?page=dapi&q=index&json=1").unwrap()
}

pub(super) fn search(query: &SearchQuery, page: PageRequest, before: Option<u64>) -> Option<Url> {
    let (allowed, excluded): (Vec<_>, Vec<_>) = RATINGS
        .into_iter()
        .partition(|(r, _)| query.ratings.allows(*r));
    let mut terms: Vec<_> = query.tags.iter().map(|t| t.as_str().to_owned()).collect();
    match allowed.as_slice() {
        [] => return None,
        [(_, name)] => terms.push(format!("rating:{name}")),
        _ => terms.extend(
            excluded
                .into_iter()
                .map(|(_, name)| format!("-rating:{name}")),
        ),
    }
    if let Some(id) = before {
        terms.push(format!("id:<{id}"));
    }
    let mut url = endpoint();
    url.query_pairs_mut()
        .append_pair("s", "post")
        .append_pair("limit", &page.size.to_string())
        .append_pair("pid", &(page.number.get() - 1).to_string())
        .append_pair("tags", &terms.join(" "));
    Some(url)
}

pub(super) fn suggestions(prefix: &str, limit: NonZeroU32) -> Url {
    // name_pattern uses LIKE. Treat wildcards inside the user's tag literally.
    let escaped = prefix
        .replace('\\', "\\\\")
        .replace('_', "\\_")
        .replace('%', "\\%");
    let mut url = endpoint();
    url.query_pairs_mut()
        .append_pair("s", "tag")
        .append_pair("limit", &limit.to_string())
        .append_pair("name_pattern", &format!("{escaped}%"))
        .append_pair("orderby", "count")
        .append_pair("order", "DESC");
    url
}
