//! The marker over real lint findings: what it allows, and what it reports about itself.

use expect_test::{Expect, expect};
use phrost_model::{LineIndex, TextRange, TextSize};

use super::{Allowances, MarkerLine};
use crate::lint::{LintSelection, lint};

/// Every finding left after the markers, then every finding about a marker, as `line:col code`.
fn check(source: &str, off: &[&str], expect: Expect) {
    let on = ["no-eval".to_owned(), "no-debug-symbols".to_owned()];
    let off = off
        .iter()
        .map(|code| (*code).to_owned())
        .collect::<Vec<_>>();
    let mut issues = lint(
        source,
        "src/Form.php",
        &[],
        None,
        LintSelection {
            on: &on,
            off: &off,
            ..Default::default()
        },
    );
    let mut allowances = Allowances::read(source);
    issues.retain(|issue| !allowances.allows(&issue.code, issue.range));
    issues.extend(allowances.findings(&off));

    let lines = LineIndex::new(source);
    let rendered = issues
        .iter()
        .map(|issue| {
            let at = lines.line_col(issue.range.start());
            format!(
                "{}:{} {}: {}\n",
                at.line + 1,
                at.col + 1,
                issue.code,
                issue.message
            )
        })
        .collect::<String>();
    expect.assert_eq(&rendered);
}

/// The shape a real project wrote: one form whose purpose is to run pasted code, and an `eval`
/// beside it that is still reported.
#[test]
fn a_marker_allows_its_code_in_the_statement_below() {
    check(
        r#"<?php
function run(string $code): void
{
    // phrost: allow no-eval -- runs the code a permitted administrator pastes
    print eval($code);
    print eval($code);
}
"#,
        &[],
        expect![[r#"
            6:11 no-eval: Unsafe use of `eval` construct.
        "#]],
    );
}

/// Every spelling of a comment, several codes, and comments between the marker and the statement.
#[test]
fn a_marker_is_any_comment_and_names_several_codes() {
    check(
        r#"<?php
function run(string $code): void
{
    # phrost: allow no-eval -- a hash comment
    eval($code);
    /* phrost: allow no-eval -- a block comment */
    eval($code);
    // phrost: allow no-eval, no-debug-symbols -- two codes, both used
    var_dump(eval($code));
    // phrost: allow no-eval -- a comment may stand between
    // because the reason runs on
    eval($code);
}
"#,
        &[],
        expect![""],
    );
}

/// Above a method it covers the method, and the body is what is below it.
#[test]
fn a_marker_above_a_member_covers_the_member() {
    check(
        r#"<?php
final class Console
{
    // phrost: allow no-eval -- the console exists to run what it is given
    public function run(string $code): mixed
    {
        return eval($code);
    }

    public function other(string $code): mixed
    {
        return eval($code);
    }
}
"#,
        &[],
        expect![[r#"
            12:16 no-eval: Unsafe use of `eval` construct.
        "#]],
    );
}

/// A docblock between the marker and what it covers, above a member and above a statement.
#[test]
fn a_docblock_between_does_not_part_the_marker_from_its_statement() {
    check(
        r#"<?php
final class Console
{
    // phrost: allow no-eval -- the console exists to run what it is given
    /**
     * Runs it.
     */
    #[\Deprecated]
    public function run(string $code): mixed
    {
        // phrost: allow no-eval -- the same
        /** @var mixed $result */
        $result = eval($code);
        return $result;
    }
}
"#,
        &[],
        expect![""],
    );
}

/// No reason: the finding stays, and the marker is reported for it.
#[test]
fn a_marker_without_a_reason_allows_nothing() {
    check(
        r#"<?php
function run(string $code): void
{
    // phrost: allow no-eval
    eval($code);
    // phrost: allow no-eval --
    eval($code);
}
"#,
        &[],
        expect![[r#"
            5:5 no-eval: Unsafe use of `eval` construct.
            7:5 no-eval: Unsafe use of `eval` construct.
            4:5 allow-without-reason: This marker does not say why the finding is deliberate, so it allows nothing.
            6:5 allow-without-reason: This marker does not say why the finding is deliberate, so it allows nothing.
        "#]],
    );
}

/// A marker left behind, a misspelt code, `all`, a code unused beside one used, and a marker on a
/// line of its own at the end of a block.
#[test]
fn a_marker_that_allows_nothing_is_reported() {
    check(
        r#"<?php
function run(string $code): void
{
    // phrost: allow no-eval -- the eval this excused was rewritten
    print $code;
    // phrost: allow no-evl -- misspelt
    eval($code);
    // phrost: allow all -- not a code
    print $code;
    // phrost: allow no-eval, no-debug-symbols -- only one of them is here
    eval($code);
    // phrost: allow -- names nothing
    print $code;
    // phrost: allow no-eval -- nothing below in this block
}
"#,
        &[],
        expect![[r#"
            7:5 no-eval: Unsafe use of `eval` construct.
            4:5 unused-allow: Nothing in the statement below reports `no-eval`, so this marker allows nothing there.
            6:5 unused-allow: Nothing in the statement below reports `no-evl`, so this marker allows nothing there.
            8:5 unused-allow: `all` is not a code: a marker names each code it allows.
            10:5 unused-allow: Nothing in the statement below reports `no-debug-symbols`, so this marker allows nothing there.
            12:5 unused-allow: This marker names no code, so it allows nothing.
            14:5 unused-allow: Nothing follows this marker for it to allow.
        "#]],
    );
}

/// A code switched off leaves its marker stale, and the marker's own codes can be switched off.
#[test]
fn the_markers_own_codes_answer_to_off() {
    let source = r#"<?php
function run(string $code): void
{
    // phrost: allow no-eval -- the rule is off, so this is stale
    eval($code);
}
"#;
    check(
        source,
        &["no-eval"],
        expect![[r#"
            4:5 unused-allow: Nothing in the statement below reports `no-eval`, so this marker allows nothing there.
        "#]],
    );
    check(source, &["no-eval", "unused-allow"], expect![""]);
}

/// Words that start like the marker and are not one, and a docblock, which documents rather than
/// excuses.
#[test]
fn only_the_marker_is_a_marker() {
    check(
        r#"<?php
function run(string $code): void
{
    // phrost: allowed here, says nobody
    eval($code);
    /** phrost: allow no-eval -- a docblock is not a marker */
    eval($code);
}
"#,
        &[],
        expect![[r#"
            5:5 no-eval: Unsafe use of `eval` construct.
            7:5 no-eval: Unsafe use of `eval` construct.
        "#]],
    );
}

/// A file with no marker costs no parse, and reads as having none.
#[test]
fn a_file_without_the_words_holds_no_marker() {
    let allowances = Allowances::read("<?php\neval($code);\n");
    assert!(allowances.markers.is_empty());
}

/// The file with the marker written for a finding at each `^`-marked word, one at a time.
fn marked(source: &str, word: &str) -> String {
    let at = source.find(word).expect("the word is in the source");
    let at = TextSize::try_from(at).expect("a short source");
    let Some(line) = MarkerLine::over(source, "some-code", TextRange::empty(at)) else {
        return "(no place)".to_owned();
    };
    let mut text = source.to_owned();
    text.insert_str(usize::from(line.at), &line.text);
    text
}

/// A marker is a PHP comment: written into markup it would be printed on the page.
#[test]
fn no_marker_is_written_into_markup() {
    let page =
        "<ul>\n  <?= $name ?>\n<?php foreach ($rows as $row): ?>\n  <li>\n<?php endforeach ?>\n";
    expect![["(no place)"]].assert_eq(&marked(page, "$name"));
    expect![["(no place)"]].assert_eq(&marked(page, "$rows"));
}

/// The arm of an `if` with no braces has no line above it that is only its own, so the marker goes
/// above the `if`.
#[test]
fn a_statement_sharing_its_line_is_marked_from_the_one_around_it() {
    // Debug-printed, because the line ends in the space the reason is typed after.
    expect![[r#"
        "<?php\nfunction f($a)\n{\n    // phrost: allow some-code -- \n    if ($a) return g($a);\n}\n"
    "#]].assert_debug_eq(&marked(
        "<?php\nfunction f($a)\n{\n    if ($a) return g($a);\n}\n",
        "g($a)",
    ));
}

/// What the action writes, once a reason follows it, allows the finding it was written for -- in
/// the body, on the name and in the docblock.
#[test]
fn a_written_marker_covers_the_finding_it_was_written_for() {
    let source = "<?php\nclass A\n{\n    /**\n     * Docs.\n     */\n    public function named()\n    {\n        inner();\n    }\n}\n";
    for word in ["Docs", "named", "inner"] {
        let text = marked(source, word).replace("-- \n", "-- why\n");
        let at = TextSize::try_from(text.find(word).expect("still there")).expect("short");
        assert!(
            Allowances::read(&text).covers("some-code", TextRange::empty(at)),
            "{word} in\n{text}"
        );
    }
}
