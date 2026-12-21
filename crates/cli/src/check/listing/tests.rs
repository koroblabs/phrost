//! What a person sees, with the control characters spelled out.

use std::path::Path;

use expect_test::{Expect, expect};

use super::{Editor, Finding, Level, Listing};

fn listing(width: usize, colours: bool) -> Listing {
    Listing {
        width,
        colours,
        editor: Editor("zed://file%file%:%line%:%column%".to_owned()),
    }
}

fn finding(line: u32, column: u32, level: Level, code: &str, message: &str) -> Finding {
    Finding {
        line,
        column,
        level,
        code: code.to_owned(),
        message: message.to_owned(),
    }
}

fn findings() -> Vec<Finding> {
    vec![
        finding(
            120,
            9,
            Level::Hint,
            "no-redundant-parentheses",
            "Redundant parentheses around expression.",
        ),
        finding(
            7,
            21,
            Level::Error,
            "undefined-method",
            "Undefined method App\\Billing\\Invoices\\MonthlyInvoice::totl(), did you mean total()?",
        ),
    ]
}

/// The links taken out, as a terminal that knows none shows them.
fn check(listing: &Listing, expect: Expect) {
    let written = listing.file(Path::new("/work"), "src/Bill.php", &findings());
    let mut shown = String::new();
    let mut rest = written.as_str();
    while let Some(at) = rest.find("\x1b]8;;") {
        shown.push_str(&rest[..at]);
        let after = &rest[at..];
        rest = &after[after.find("\x1b\\").unwrap() + 2..];
    }
    shown.push_str(rest);
    expect.assert_eq(&shown.replace('\x1b', "^"));
}

#[test]
fn a_file_is_one_heading_and_its_findings_in_order() {
    check(
        &listing(80, false),
        expect![[r#"
        src/Bill.php
          7:21   error    Undefined method App\Billing\Invoices\MonthlyInvoice::totl(),
                          did you mean total()?
                          undefined-method
          120:9  hint     Redundant parentheses around expression.
                          no-redundant-parentheses
    "#]],
    );
}

#[test]
fn a_level_is_a_colour() {
    check(
        &listing(120, true),
        expect![[r#"
        ^[1msrc/Bill.php^[0m
          7:21   ^[31merror^[0m    Undefined method App\Billing\Invoices\MonthlyInvoice::totl(), did you mean total()?
                          ^[90mundefined-method^[0m
          120:9  ^[90mhint^[0m     Redundant parentheses around expression.
                          ^[90mno-redundant-parentheses^[0m
    "#]],
    );
}

/// A narrow one wraps by itself better than a word a line would.
#[test]
fn a_narrow_terminal_is_left_to_wrap() {
    check(
        &listing(30, false),
        expect![[r#"
        src/Bill.php
          7:21   error    Undefined method App\Billing\Invoices\MonthlyInvoice::totl(), did you mean total()?
                          undefined-method
          120:9  hint     Redundant parentheses around expression.
                          no-redundant-parentheses
    "#]],
    );
}

#[test]
fn a_place_is_a_link_to_the_editor() {
    let written = listing(80, false).file(
        Path::new("/my work"),
        "src/Bill.php",
        &[finding(7, 21, Level::Error, "no-eval", "Unsafe.")],
    );
    expect![[r#"
        ^]8;;zed://file/my%20work/src/Bill.php:7:21^\src/Bill.php^]8;;^\
          ^]8;;zed://file/my%20work/src/Bill.php:7:21^\7:21^]8;;^\  error    Unsafe.
                         no-eval
    "#]]
    .assert_eq(&written.replace('\x1b', "^"));
}

#[test]
fn the_totals_put_what_matters_first() {
    let mut all = findings();
    all.extend(findings().into_iter().take(1));
    expect![[r#"
        1 error, 2 hints

             1  undefined-method
             2  no-redundant-parentheses
    "#]]
    .assert_eq(&listing(80, false).totals(&all));
}

#[test]
fn the_editor_is_the_one_named_then_the_terminals_then_the_projects() {
    let root = std::env::temp_dir().join(format!("phrost-editor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".idea")).unwrap();
    let of = |set: &'static [(&'static str, &'static str)]| {
        let editor = Editor::of(&root, |name| {
            set.iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| (*value).to_owned())
        });
        editor.url(Path::new("/a.php"), 3, 5)
    };
    let mut seen = vec![
        of(&[
            ("PHROST_EDITOR_URL", "x://%file%?%line%"),
            ("ZED_TERM", "true"),
        ]),
        of(&[("ZED_TERM", "true")]),
        of(&[("TERM_PROGRAM", "vscode")]),
        of(&[]),
    ];
    // Two editors' settings in one project say nothing about whose terminal this is.
    std::fs::create_dir_all(root.join(".zed")).unwrap();
    seen.push(of(&[]));
    let _ = std::fs::remove_dir_all(&root);
    expect![[r#"
        x:///a.php?3
        zed://file/a.php:3:5
        vscode://file/a.php:3:5
        phpstorm://open?file=/a.php&line=3&column=5
        file:///a.php
    "#]]
    .assert_eq(&format!("{}\n", seen.join("\n")));
}
