use expect_test::{Expect, expect};

use super::capture_groups;

/// Every group as `index[:name]` with a `?` when a match may leave it out, or `refused`.
fn check(pattern: &str, expect: Expect) {
    let rendered = match capture_groups(pattern) {
        None => "refused".to_owned(),
        Some(captures) => captures
            .names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let mut out = (index + 1).to_string();
                if let Some(name) = name {
                    out.push(':');
                    out.push_str(name);
                }
                if index + 1 > captures.filled {
                    out.push('?');
                }
                out
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    expect.assert_eq(&rendered);
}

#[test]
fn plain_groups_are_all_filled() {
    check(r"/(\d+)-(\w+)/", expect!["1 2"]);
    check(r"/^\s*$/", expect![""]);
}

#[test]
fn a_group_that_may_match_zero_times_is_filled_only_when_a_later_one_is() {
    check(
        r"/(a)?(b)*(c)+(d){0,2}(e){1,3}(f){,4}/",
        expect!["1 2 3 4 5 6?"],
    );
    check(r"/((x)(y))?z/", expect!["1? 2? 3?"]);
    check(r"/(a)??(b)*+/", expect!["1? 2?"]);
}

#[test]
fn a_branch_fills_the_groups_before_its_own() {
    check(r"/(a)|(b)/", expect!["1 2?"]);
    check(r"/(x)(?:(a)|(b))(y)/", expect!["1 2 3 4"]);
    // Each branch fills what comes before it, so the key is there whichever was taken: `'a'`, or
    // `''` beside `[2]`. And a branch with no group at all fills nothing.
    check(r"/(a)|(b)|c/", expect!["1? 2?"]);
    check(r"/((a)|(b))(c)?/", expect!["1 2 3? 4?"]);
}

#[test]
fn named_groups_take_a_number_too() {
    check(
        r"/(?<year>\d{4})-(?P<month>\d\d)-(?'day'\d\d)(?<time>T.+)?/",
        expect!["1:year 2:month 3:day 4:time?"],
    );
}

#[test]
fn what_does_not_capture() {
    check(
        r"/(?:a)(?i)(?i:b)(?=c)(?<=d)(?>e)(?#note)(?R)(?1)(?-1)(?&n)(?P=n)(*UTF8)(z)/",
        expect!["1"],
    );
    check(r"/(?!(a))(?<!(b))(c)/", expect!["1 2 3"]);
}

#[test]
fn a_class_an_escape_and_a_quote_hold_no_groups() {
    check(r"/[(|)\]](\()[^]()][[:alpha:](](x)/", expect!["1 2"]);
    check(r"/\Q(a)|\E(b)\p{L}{2}\x{41}/", expect!["1"]);
}

#[test]
fn the_delimiters_and_modifiers() {
    check(r"#(a)/(b)#i", expect!["1 2"]);
    check(r"{(a)\}(b)}", expect!["1 2"]);
    check(r"((a)(b))x", expect!["1 2"]);
    check("  ~(a)~", expect!["1"]);
    check(r"/(a)(?<b>b)/n", expect!["1:b"]);
    check("/(a) # (b)\n (c)?/x", expect!["1 2?"]);
}

#[test]
fn what_is_refused() {
    check(r"/(?|(a)|(b))/", expect!["refused"]);
    check(r"/(?(1)a|b)/", expect!["refused"]);
    check(r"/(?<n>a)(?<n>b)/J", expect!["refused"]);
    check(r"/(a/", expect!["refused"]);
    check(r"/a)/", expect!["refused"]);
    check(r"abc", expect!["refused"]);
    check(r"/unclosed", expect!["refused"]);
}
