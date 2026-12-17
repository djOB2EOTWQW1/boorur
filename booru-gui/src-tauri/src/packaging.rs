use booru_core::{Rating, SearchQuery};

#[tauri::command]
pub fn packaging_ratings() -> [bool; 5] {
    let query = SearchQuery::new(Vec::new());
    [
        Rating::Safe,
        Rating::General,
        Rating::Sensitive,
        Rating::Questionable,
        Rating::Explicit,
    ]
    .map(|rating| query.ratings.allows(rating))
}

#[cfg(test)]
mod tests {
    #[test]
    fn diagnostic_exposes_only_safe_and_general_for_a_new_search() {
        assert_eq!(
            super::packaging_ratings(),
            [true, true, false, false, false]
        );
    }
}
