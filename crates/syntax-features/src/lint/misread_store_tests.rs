//! `no-dead-store` and `no-redundant-variable` on the shapes mago's walker misreads (see
//! [`super::misread_store`]), each beside a store that really is dead and stays reported.

use expect_test::expect;

use super::*;

/// Each finding with the line it is on.
fn render(source: &str) -> String {
    let issues = lint(
        source,
        "src/Paths.php",
        &[],
        None,
        LintSelection {
            on: &[
                "no-dead-store".to_owned(),
                "no-redundant-variable".to_owned(),
            ],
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
            let line = source[at..].lines().next().unwrap_or_default().trim();
            format!("{}: {line}\n", issue.code)
        })
        .collect()
}

#[test]
fn a_write_through_a_reference_is_used() {
    let source = r#"<?php
function put(?array &$data, string $path, mixed $value): void
{
    $data ??= [];
    $cursor = &$data;
    foreach (explode('.', $path) as $part) {
        $cursor = &$cursor[$part];
    }
    $cursor = $value;
}

function control(mixed $value): void
{
    $kept = $value;
}
"#;
    expect![[r#"
        no-redundant-variable: $kept = $value;
    "#]]
    .assert_eq(&render(source));
}

#[test]
fn a_variable_another_is_bound_to_is_used() {
    let source = r#"<?php
function alias(): array
{
    $count = 0;
    $seen = ['count' => &$count];
    $count = 3;
    return $seen;
}
"#;
    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

#[test]
fn elements_written_by_destructuring_do_not_overwrite_their_array() {
    let source = r#"<?php
function split(): array
{
    $row = load();
    [$row['DAY'], $row['SFX']] = parts((string) $row['DAY']);
    $k = 'a';
    [$other[$k]] = [1];
    return [$row, $other];
}

function control(): array
{
    $pair = load();
    [$pair, $rest] = parts('x');
    return [$pair, $rest];
}
"#;
    expect![[r#"
        no-dead-store: $pair = load();
    "#]]
    .assert_eq(&render(source));
}

#[test]
fn a_store_overwritten_on_a_branch_of_an_expression_is_read_on_the_other() {
    let source = r#"<?php
function pick(bool $cond, ?string $given): array
{
    $a = 'a';
    $cond && $a = 'b';
    $o = 'a';
    $cond || $o = 'b';
    $n = 'a';
    $given ?? $n = 'b';
    $t = 'a';
    $cond ? $t = 'b' : null;
    return [$a, $o, $n, $t];
}

function control(bool $cond): string
{
    $x = 'a';
    $x = $cond ? 'b' : 'c';
    return $x;
}
"#;
    expect![[r#"
        no-dead-store: $x = 'a';
    "#]]
    .assert_eq(&render(source));
}
