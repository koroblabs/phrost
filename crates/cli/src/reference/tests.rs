use std::collections::HashMap;

use super::*;

/// The file in the repository is what `phrost checks` prints. A check added, a code renamed or a
/// mago upgrade fails here until the reference is taken again.
#[test]
fn the_reference_in_the_repository_is_what_the_code_says() {
    expect_test::expect_file!["../../../../docs/checks.md"].assert_eq(&Reference::render());
}

/// A check that waits to be asked for has to be asked for by a code it reports, or naming that
/// code in `on` would switch on nothing.
#[test]
fn a_check_is_asked_for_by_one_of_its_own_codes() {
    for check in check_catalogue() {
        if let Some(code) = check.asked_for {
            assert!(
                check.codes.contains(&code),
                "asked for by `{code}`, reports {:?}",
                check.codes
            );
        }
    }
}

/// One code, one meaning: a code two checks report would be switched on and off for both at once,
/// and the reference would describe it twice. Only the same judgement over two kinds of input may
/// share one -- a catalog key in PHP and in a configuration file, a Twig attribute in a template
/// and in PHP that embeds one.
#[test]
fn every_code_belongs_to_one_check() {
    let mut owners: HashMap<&str, Vec<&str>> = HashMap::new();
    for check in check_catalogue() {
        for code in check.codes {
            owners.entry(code).or_default().push(check.about);
        }
    }
    let shared = owners
        .iter()
        .filter(|(_, abouts)| abouts.len() > 1)
        .map(|(code, _)| *code)
        .filter(|code| !["unknown-catalog-key", "undefined-attribute"].contains(code))
        .collect::<Vec<_>>();
    assert!(
        shared.is_empty(),
        "codes reported by two checks: {shared:?}"
    );
}

/// A code a lint rule and a check both answer to would be switched for both by one line.
#[test]
fn no_check_shares_a_code_with_a_lint_rule() {
    let rules = phrost_syntax_features::lint::catalogue::catalogue(&[]);
    let clashes = check_catalogue()
        .iter()
        .flat_map(|check| check.codes.iter())
        .filter(|code| rules.iter().any(|rule| rule.code == **code))
        .collect::<Vec<_>>();
    assert!(clashes.is_empty(), "{clashes:?}");
}
