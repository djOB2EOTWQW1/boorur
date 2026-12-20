use booru_core::{PostTag, Tag, blacklist::*};

fn tags(s: &str) -> Vec<PostTag> {
    s.split_whitespace()
        .map(|t| PostTag {
            name: Tag::new(t).unwrap(),
            category: None,
        })
        .collect()
}
fn matches(rule: &str, s: &str) -> bool {
    Expression::parse(rule).unwrap().unwrap().matches(&tags(s))
}

#[test]
fn truth_tables() {
    for n in 0..8 {
        let present = |names: [&str; 3]| {
            names
                .into_iter()
                .enumerate()
                .filter(|(i, _)| n & (1 << i) != 0)
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let t = present(["1boy", "1girl", "multiple_girls"]);
        for rule in [
            "1boy -1girl -multiple_girls",
            "1boy -(1girl OR multiple_girls)",
        ] {
            assert_eq!(matches(rule, &t), n == 1);
        }
        let t = present(["cat", "dog", "white"]);
        assert_eq!(matches("cat OR dog white", &t), n >= 5);
        assert_eq!(matches("cat OR (dog AND white)", &t), n & 1 != 0 || n >= 6);
    }
}
#[test]
fn literals_masks_and_comments() {
    for rule in ["", "  # a", "\t"] {
        assert!(Expression::parse(rule).unwrap().is_none())
    }
    assert!(matches(
        "(mercy_(overwatch) OR cat) -dog # why",
        "mercy_(overwatch)"
    ));
    assert!(matches(r#""OR" "a#b" "(cat)" "-dog""#, "OR a#b (cat) -dog"));
    assert!(matches("bad_*", "bad_"));
    assert!(matches("cat OR(dog)", "dog"));
    assert!(matches(r#"cat "OR(dog)""#, "cat OR(dog)"));
    assert!(matches("*a*б**z", "яяaббz"));
    assert!(!matches("bad_*", "Bad_1 xbad_"));
    assert!(!matches(r#""bad_*""#, "bad_1"));
    assert!(!matches("a*b", "a b"));
    assert!(matches("a*b", "aab"));
    assert!(matches("-*", ""));
}
#[test]
fn errors_and_bounds() {
    for rule in [
        "-",
        "()",
        "cat OR",
        "OR dog",
        "a AND OR b",
        "a)",
        "(b",
        "a_(b",
        "\"",
        "a \"b c\"",
        "a\nb",
        "a \"\"",
        "cat (dog OR )",
    ] {
        assert!(Expression::parse(rule).is_err(), "{rule}");
    }
    assert_eq!(Expression::parse("ёж AND )").unwrap_err().column, 8);
    for (good, bad) in [
        ("я".repeat(2048), "я".repeat(2049)),
        ("a ".repeat(128), "a ".repeat(129)),
        (vec!["a"; 128].join(" AND "), vec!["a"; 129].join(" AND ")),
        (
            format!("{}x{}", "(".repeat(32), ")".repeat(32)),
            format!("{}x{}", "(".repeat(33), ")".repeat(33)),
        ),
    ] {
        assert!(Expression::parse(&good).is_ok());
        assert!(Expression::parse(&bad).is_err());
    }
}

use booru_core::SiteId;

fn site(s: &str) -> SiteId {
    SiteId::new(s).unwrap()
}
fn rule(id: u64, scope: Scope, s: &str) -> Rule {
    Rule {
        id: RuleId(id),
        scope,
        enabled: true,
        except: Default::default(),
        expression: Expression::parse(s).unwrap().unwrap(),
    }
}
#[test]
fn duplicates_are_advisory_and_scoped() {
    let a = site("a");
    let mut rules = vec![
        rule(1, Scope::Global, "cat white"),
        rule(2, Scope::Global, "cat AND (white) # other"),
        rule(3, Scope::Site(a.clone()), "cat white"),
        rule(4, Scope::Global, "white cat"),
    ];
    assert_eq!(duplicates(&rules), [(RuleId(1), RuleId(2))]);
    rules[0].except.insert(a.clone());
    rules[3].enabled = false;
    let hits = |site: SiteId, globals| {
        ActiveRules::new(site, globals, &rules).matches(&tags("cat white white"))
    };
    assert_eq!(hits(a.clone(), true), [RuleId(2), RuleId(3)]);
    assert_eq!(hits(a, false), [RuleId(3)]);
    assert_eq!(hits(site("b"), true), [RuleId(1), RuleId(2)]);
    assert!(hits(site("b"), false).is_empty());
}
