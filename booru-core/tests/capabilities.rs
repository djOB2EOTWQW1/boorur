use booru_core::{LimitParameter, ProviderError, SearchTagLimit, SiteCapabilities};
use std::num::NonZeroU32;

#[test]
fn validates_each_inclusive_maximum_and_reports_the_offending_parameter() {
    let two = NonZeroU32::new(2).unwrap();
    let three = NonZeroU32::new(3).unwrap();
    let caps = SiteCapabilities {
        search_tag_limit: SearchTagLimit::Maximum(two),
        max_page_size: Some(two),
        max_suggestions: Some(two),
        ..SiteCapabilities::default()
    };
    assert_eq!(caps.validate_search(2, two), Ok(()));
    assert_eq!(caps.validate_suggestions(two), Ok(()));
    for (result, parameter) in [
        (caps.validate_search(3, two), LimitParameter::SearchTags),
        (caps.validate_search(2, three), LimitParameter::PageSize),
        (
            caps.validate_suggestions(three),
            LimitParameter::Suggestions,
        ),
    ] {
        assert_eq!(
            result,
            Err(ProviderError::LimitExceeded {
                parameter,
                maximum: two,
                requested: 3
            })
        );
    }
}

#[test]
fn unknown_limits_allow_requests_and_disabled_suggestions_report_the_operation() {
    let caps = SiteCapabilities::default();
    assert_eq!(caps.validate_search(usize::MAX, NonZeroU32::MAX), Ok(()));
    assert_eq!(caps.validate_suggestions(NonZeroU32::MAX), Ok(()));
    let disabled = SiteCapabilities {
        supports_tag_suggestions: false,
        ..caps
    };
    assert_eq!(
        disabled.validate_suggestions(NonZeroU32::MIN),
        Err(ProviderError::UnsupportedOperation {
            operation: "suggest_tags"
        })
    );
}
