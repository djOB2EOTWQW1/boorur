use booru_api::{danbooru, yandere};
use booru_core::Rating::{self, Explicit, General, Questionable, Safe, Sensitive};

#[test]
fn yandere_rating_codes() {
    for (code, rating) in [("s", Safe), ("q", Questionable), ("e", Explicit)] {
        assert_eq!(yandere::map_rating(code), Ok(rating));
    }
}

#[test]
fn danbooru_rating_codes() {
    for (code, rating) in [
        ("g", General),
        ("s", Sensitive),
        ("q", Questionable),
        ("e", Explicit),
    ] {
        assert_eq!(danbooru::map_rating(code), Ok(rating));
    }
}

#[test]
fn invalid_codes_preserve_the_site_and_raw_input_in_an_error() {
    for (site, map) in [
        (
            "yande.re",
            yandere::map_rating as fn(&str) -> Result<Rating, _>,
        ),
        ("danbooru", danbooru::map_rating),
    ] {
        for code in ["", "  ", "?", "S", " s"] {
            let error = map(code).unwrap_err();
            assert_eq!(error.site, site);
            assert_eq!(error.code, code);
        }
    }
    assert!(yandere::map_rating("g").is_err());
}
