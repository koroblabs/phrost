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

/// A `$` inside the type is not the name the tag gives, and a `//` line between the docblock and
/// the assignment does not detach it -- PHP-Parser hands PHPStan the docblock all the same.
#[test]
fn the_name_is_read_after_the_type() {
    let source = "<?php\n\nfunction a(Db $db): callable\n{\n    /** @var callable(Row $row): bool $filter */\n    $filter = $db->filter();\n    return $filter;\n}\n\nfunction b(Db $db): Closure\n{\n    /** @var Closure(int $id): void */\n    $callback = $db->callback();\n    return $callback;\n}\n\nfunction c(Db $db): mixed\n{\n    /** @var ($x is int ? A : B) $picked */\n    $picked = $db->pick();\n    return $picked;\n}\n\nfunction d(Db $db): int\n{\n    /** @var int see $limit */\n    $count = $db->count();\n    return $count;\n}\n\nfunction e(Db $db): array\n{\n    /** @var list<int> $ids */\n    // Read once, before the cache warms.\n    $ids = $db->ids();\n    return $ids;\n}\n\nfunction f(Db $db): array\n{\n    /** @var $rows list<int> */\n    $rows = $db->all();\n    return $rows;\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// A type over several lines names the variable after its closing bracket, and that is the one
/// compared.
#[test]
fn a_type_over_several_lines_names_its_variable_at_the_end() {
    let source = "<?php\n\nfunction a(Db $db): array\n{\n    /**\n     * @var array{\n     *     id: int,\n     *     label: string,\n     * } $other\n     */\n    $row = $db->row();\n    return $row;\n}\n\nfunction b(Db $db): array\n{\n    /**\n     * @var array{\n     *     id: int,\n     * } $kept\n     */\n    $kept = $db->row();\n    return $kept;\n}\n";

    expect![[r#"
        Warning inline-variable-return: $row = $db->row();
    "#]]
    .assert_eq(&render(source));
}
