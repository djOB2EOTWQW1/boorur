use std::num::NonZeroU32;

use booru_core::{PageRequest, Rating, SearchQuery, Tag};
use reqwest::Url;

/// None means that none of the selected ratings exist on this site.
pub(super) fn search(query: &SearchQuery, page: PageRequest) -> Option<Url> {
    // Moebooru accepts one rating or one excluded rating in a search.
    let allowed =
        [Rating::Safe, Rating::Questionable, Rating::Explicit].map(|r| query.ratings.allows(r));
    let filter = match allowed {
        [false, false, false] => return None,
        [true, false, false] => Some("rating:s"),
        [false, true, false] => Some("rating:q"),
        [false, false, true] => Some("rating:e"),
        [false, true, true] => Some("-rating:s"),
        [true, false, true] => Some("-rating:q"),
        [true, true, false] => Some("-rating:e"),
        [true, true, true] => None,
    };
    let tags = query
        .tags
        .iter()
        .map(Tag::as_str)
        .chain(filter)
        .collect::<Vec<_>>()
        .join(" ");
    let mut url = Url::parse("https://yande.re/post.json").expect("valid yande.re endpoint");
    url.query_pairs_mut()
        .append_pair("tags", &tags)
        .append_pair("page", &page.number.to_string())
        .append_pair("limit", &page.size.to_string())
        .append_pair("api_version", "2")
        .append_pair("include_tags", "1");
    Some(url)
}

pub(super) fn suggestions(prefix: &str, limit: NonZeroU32) -> Url {
    let mut url = Url::parse("https://yande.re/tag.json").expect("valid yande.re endpoint");
    url.query_pairs_mut()
        .append_pair("name", &format!("{prefix}*"))
        .append_pair("order", "count")
        .append_pair("limit", &limit.to_string());
    url
}
