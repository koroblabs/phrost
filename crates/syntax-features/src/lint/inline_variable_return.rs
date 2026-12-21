//! `inline-variable-return` quiet about an assignment whose docblock types the variable. See
//! [`super::annotated_return`] for why the variable is where the type has to be written.

use expect_test::expect;

use super::*;

/// Every finding, with the line it starts on.
fn render(source: &str) -> String {
    let issues = lint(
        source,
        "src/Reasons.php",
        &[],
        None,
        LintSelection {
            on: &["inline-variable-return".to_owned()],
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
            format!("{:?} {}: {rest}\n", issue.severity, issue.code)
        })
        .collect()
}

/// The shape a real project wrote: the variable exists to carry the narrowed type.
#[test]
fn a_variable_its_docblock_types_is_not_reported() {
    let source = "<?php\n\nfunction reasons(Db $db): array\n{\n    /** @var list<array{code: string, label: string}> $rows */\n    $rows = $db->select('reason')->fetchAll();\n    return $rows;\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// A tag naming no variable, on several lines, and the tools' own spellings.
#[test]
fn every_spelling_of_the_tag_counts() {
    let source = "<?php\n\nfunction a(Db $db): array\n{\n    /** @var list<string> */\n    $names = $db->column();\n    return $names;\n}\n\nfunction b(Db $db): array\n{\n    /**\n     * The rows, oldest first.\n     *\n     * @phpstan-var list<array{id: int}> $rows\n     */\n    $rows = $db->all();\n    return $rows;\n}\n\nfunction c(Db $db): array\n{\n    /** @psalm-var non-empty-list<int> $ids */\n    $ids = $db->ids();\n    return $ids;\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// What the rule is for, untouched: nothing typed, a tag about another variable, a plain comment,
/// and a docblock with a statement between it and the assignment.
#[test]
fn an_assignment_nothing_types_is_still_reported() {
    let source = "<?php\n\nfunction a(Db $db): array\n{\n    $kept = $db->all();\n    return $kept;\n}\n\nfunction b(Db $db): array\n{\n    /** @var list<int> $other */\n    $named = $db->all();\n    return $named;\n}\n\nfunction c(Db $db): array\n{\n    // @var list<int> $plain\n    $plain = $db->all();\n    return $plain;\n}\n\nfunction d(Db $db): array\n{\n    /** @var list<int> $far */\n    $db->open();\n    $far = $db->all();\n    return $far;\n}\n\nfunction e(Db $db): array\n{\n    /** @variant list<int> */\n    $wrong = $db->all();\n    return $wrong;\n}\n";

    expect![[r#"
        Warning inline-variable-return: $kept = $db->all();
        Warning inline-variable-return: $named = $db->all();
        Warning inline-variable-return: $plain = $db->all();
        Warning inline-variable-return: $far = $db->all();
        Warning inline-variable-return: $wrong = $db->all();
    "#]]
    .assert_eq(&render(source));
}
