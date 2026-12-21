//! `no-empty-catch-clause` quiet about a `catch` whose comment says why it is empty. See
//! [`super::explained_catch`] for why a comment is the decision the rule asks for.

use expect_test::expect;

use super::*;

/// Every finding, with the line it starts on, so two clauses of one `try` can be told apart.
fn render(source: &str) -> String {
    let issues = lint(
        source,
        "src/Runner.php",
        &[],
        None,
        LintSelection {
            on: &["no-empty-catch-clause".to_owned()],
            ..Default::default()
        },
    );
    if issues.is_empty() {
        return "no findings\n".to_owned();
    }
    issues
        .iter()
        .map(|issue| {
            let at = usize::from(issue.range.start());
            let rest = source[at..].lines().next().unwrap_or_default();
            format!(
                "{:?} {}: {}\n  at: {rest}\n",
                issue.severity, issue.code, issue.message
            )
        })
        .collect()
}

/// The shape a real project wrote: the exception is the expected path, and the comment says so.
#[test]
fn a_comment_inside_the_block_says_the_silence_is_meant() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try {\n        insert_row();\n    } catch (DuplicateKey) {\n        // A concurrent call pinned it first; that pin stands.\n    }\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// What the rule is for, untouched: nothing in the braces but space.
#[test]
fn a_block_with_nothing_in_it_is_still_reported() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try {\n        insert_row();\n    } catch (DuplicateKey $e) {\n\n    }\n}\n";

    expect![[r#"
        Warning no-empty-catch-clause: Do not use empty `catch` blocks.
          at: catch (DuplicateKey $e) {
    "#]]
    .assert_eq(&render(source));
}

/// Every spelling of a comment is one: `#`, a block comment and a docblock.
#[test]
fn every_spelling_of_a_comment_explains_the_block() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try { a(); } catch (A) { # gone already\n    }\n    try { b(); } catch (B) { /* gone already */ }\n    try { c(); } catch (C) {\n        /** gone already */\n    }\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// The comment explains its own clause and no other: the second `catch` of the same `try` is as
/// empty as it ever was.
#[test]
fn a_comment_explains_only_the_clause_it_is_in() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try {\n        insert_row();\n    } catch (DuplicateKey) {\n        // Pinned first; that pin stands.\n    } catch (Timeout) {\n    }\n}\n";

    expect![[r#"
        Warning no-empty-catch-clause: Do not use empty `catch` blocks.
          at: catch (Timeout) {
    "#]]
    .assert_eq(&render(source));
}

/// A comment outside the braces is about something else as far as the tree can tell -- the line
/// above the `catch`, the one after the block, a note inside the parentheses.
#[test]
fn a_comment_outside_the_braces_is_not_an_explanation() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try {\n        insert_row();\n    }\n    // Retry below.\n    catch (/* any */ DuplicateKey) {\n    }\n    // Carry on.\n}\n";

    expect![[r#"
        Warning no-empty-catch-clause: Do not use empty `catch` blocks.
          at: catch (/* any */ DuplicateKey) {
    "#]]
    .assert_eq(&render(source));
}

/// mago looks through a nested block and a stray `;` when it decides a body is empty, so a
/// comment inside either is still inside the clause.
#[test]
fn a_comment_inside_a_nested_empty_block_still_counts() {
    let source = "<?php\n\nfunction pin(): void\n{\n    try {\n        insert_row();\n    } catch (DuplicateKey) {\n        {\n            // Pinned first.\n        };\n    }\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}
