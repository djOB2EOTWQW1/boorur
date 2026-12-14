use std::collections::HashSet;
use std::num::NonZeroU32;

use booru_core::{PageRequest, ProviderError, Rating, SearchQuery, SiteCapabilities, Tag};
use reqwest::Url;

// Danbooru PostQuery::UNLIMITED_METATAGS. Negation doesn't change a term's cost.
const FREE_METATAGS: &[&str] = &[
    "status",
    "rating",
    "limit",
    "is",
    "id",
    "date",
    "age",
    "filesize",
    "filetype",
    "parent",
    "child",
    "md5",
    "width",
    "height",
    "duration",
    "mpixels",
    "ratio",
    "score",
    "upvote",
    "downvotes",
    "favcount",
    "embedded",
    "tagcount",
    "pixiv_id",
    "pixiv",
];

fn counted_tags(tags: &[Tag]) -> usize {
    tags.iter()
        .map(|tag| tag.as_str().trim_start_matches(['-', '~']).to_lowercase())
        .filter(|term| !matches!(term.as_str(), "and" | "or" | "(" | ")"))
        .filter(|term| {
            !term
                .split_once(':')
                .is_some_and(|(name, _)| FREE_METATAGS.contains(&name))
        })
        .collect::<HashSet<_>>()
        .len()
}

pub(super) fn search(
    query: &SearchQuery,
    page: PageRequest,
    caps: SiteCapabilities,
) -> Result<Option<Url>, ProviderError> {
    let ratings = [
        (Rating::General, "g"),
        (Rating::Sensitive, "s"),
        (Rating::Questionable, "q"),
        (Rating::Explicit, "e"),
    ];
    let allowed: Vec<_> = ratings
        .iter()
        .filter(|(rating, _)| query.ratings.allows(*rating))
        .map(|(_, code)| *code)
        .collect();
    if allowed.is_empty() {
        return Ok(None);
    }
    caps.validate_search(counted_tags(&query.tags), page.size)?;
    let mut terms: Vec<_> = query.tags.iter().map(Tag::as_str).collect();
    // Group an explicit disjunction so the generated filter applies to every branch.
    if allowed.len() < ratings.len() && terms.iter().any(|term| term.eq_ignore_ascii_case("or")) {
        terms.insert(0, "(");
        terms.push(")");
    }
    let filter;
    if allowed.len() < ratings.len() {
        filter = format!("rating:{}", allowed.join(","));
        terms.push(&filter);
    }
    let mut url = Url::parse("https://danbooru.donmai.us/posts.json").unwrap();
    url.query_pairs_mut()
        .append_pair("tags", &terms.join(" "))
        .append_pair("page", &page.number.to_string())
        .append_pair("limit", &page.size.to_string());
    Ok(Some(url))
}

pub(super) fn suggestions(prefix: &str, limit: NonZeroU32) -> Url {
    let pattern = format!("{}*", prefix.replace('\\', "\\\\").replace('*', "\\*"));
    let mut url = Url::parse("https://danbooru.donmai.us/tags.json").unwrap();
    url.query_pairs_mut()
        .append_pair("search[name_matches]", &pattern)
        .append_pair("search[order]", "count")
        .append_pair("limit", &limit.to_string());
    url
}
