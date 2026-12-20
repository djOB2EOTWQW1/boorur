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

#[test]
fn effective_ratings_do_not_substitute_another_sites_safe_rating() {
    let yande = [Safe, Questionable, Explicit];
    let other = [General, Sensitive, Questionable, Explicit];
    let default = RatingSelection::Default;
    assert_eq!(
        default.for_site(&yande),
        RatingSelection::Explicit([Safe].into())
    );
    assert_eq!(
        default.for_site(&other),
        RatingSelection::Explicit([General].into())
    );
    let empty = RatingSelection::Explicit(Default::default());
    assert_eq!(empty.for_site(&yande), empty);
    assert_eq!(
        RatingSelection::Explicit([Safe].into()).for_site(&other),
        empty
    );
    assert_eq!(
        RatingSelection::Explicit([General, Questionable].into()).for_site(&yande),
        RatingSelection::Explicit([Questionable].into())
    );
}
