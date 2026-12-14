use booru_core::{SiteId, Tag, TagError};

#[test]
fn accepts_new_site_keys_and_preserves_their_spelling() {
    for key in ["yande.re", "test-site_2", "7"] {
        assert_eq!(SiteId::new(key).unwrap().as_str(), key);
    }
}

#[test]
fn rejects_site_keys_outside_the_ascii_grammar() {
    for key in [
        "", "New", "сайт", "a b", "a/b", r"a\b", ".", "..", "-a", "_a", "a:b", "a\n",
    ] {
        assert!(SiteId::new(key).is_err(), "{key:?}");
    }
}

#[test]
fn trims_only_the_edges_of_a_tag_and_preserves_its_name() {
    assert_eq!(Tag::new(""), Err(TagError::Empty));
    for space in [' ', '\t', '\u{a0}', '\u{3000}'] {
        let padded = format!("{space}青_blue{space}");
        assert_eq!(Tag::new(&padded).unwrap().as_str(), "青_blue");
        assert_eq!(Tag::new(&space.to_string()), Err(TagError::Empty));
        assert_eq!(
            Tag::new(&format!("blue{space}hair")),
            Err(TagError::InternalWhitespace)
        );
    }
}
