use Rating::{Explicit, General, Questionable, Safe, Sensitive};
use booru_core::{Rating, RatingSelection, SearchQuery, Tag};

const ALL: [Rating; 5] = [Safe, General, Sensitive, Questionable, Explicit];

#[test]
fn new_query_uses_the_safe_default() {
    let query = SearchQuery::new(vec![Tag::new("blue_hair").unwrap()]);
    assert_eq!(query.tags[0].as_str(), "blue_hair");
    assert_eq!(query.ratings, RatingSelection::Default);
    for (rating, allowed) in ALL.into_iter().zip([true, true, false, false, false]) {
        assert_eq!(query.ratings.allows(rating), allowed, "{rating:?}");
    }
}

#[test]
fn explicitly_empty_selection_rejects_all_ratings() {
    let query = SearchQuery {
        tags: vec![],
        ratings: RatingSelection::Explicit(Default::default()),
    };
    for rating in ALL {
        assert!(!query.ratings.allows(rating), "{rating:?}");
    }
}

#[test]
fn explicit_selection_admits_exactly_the_chosen_ratings() {
    for chosen in ALL {
        let selection = RatingSelection::Explicit([chosen].into());
        for rating in ALL {
            assert_eq!(selection.allows(rating), rating == chosen);
        }
    }
    let selection = RatingSelection::Explicit([Safe, Explicit].into());
    assert!(selection.allows(Safe));
    assert!(selection.allows(Explicit));
    assert!(!selection.allows(General));
}
