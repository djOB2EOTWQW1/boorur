use booru_api::{
    danbooru::{self, AccountAccess},
    yandere,
};
use booru_core::{LimitParameter, ProviderError, SearchTagLimit};
use std::num::NonZeroU32;

#[test]
fn danbooru_validates_against_the_current_account_level() {
    let one = NonZeroU32::MIN;
    for (access, count) in [(AccountAccess::Anonymous, 2), (AccountAccess::Member, 3)] {
        let caps = danbooru::capabilities(access);
        let maximum = NonZeroU32::new(count).unwrap();
        assert_eq!(caps.search_tag_limit, SearchTagLimit::Maximum(maximum));
        assert_eq!(caps.validate_search(count as usize, one), Ok(()));
        assert_eq!(
            caps.validate_search(count as usize + 1, one),
            Err(ProviderError::LimitExceeded {
                parameter: LimitParameter::SearchTags,
                maximum,
                requested: count as usize + 1,
            })
        );
    }
    let upgraded = danbooru::capabilities(AccountAccess::GoldOrAbove);
    assert_eq!(upgraded.search_tag_limit, SearchTagLimit::Unlimited);
    assert_eq!(upgraded.validate_search(usize::MAX, one), Ok(()));
    assert_eq!(upgraded.max_page_size, NonZeroU32::new(200));
    let unknown = danbooru::capabilities(AccountAccess::Unknown);
    assert_eq!(unknown.search_tag_limit, SearchTagLimit::Unknown);
    assert_eq!(unknown.validate_search(4, one), Ok(()));
}

#[test]
fn yandere_exposes_suggestions_and_unknown_limits() {
    let caps = yandere::capabilities();
    assert!(caps.supports_tag_suggestions);
    assert_eq!(caps.search_tag_limit, SearchTagLimit::Unknown);
    assert_eq!(caps.max_page_size, None);
    assert_eq!(caps.max_suggestions, None);
}
