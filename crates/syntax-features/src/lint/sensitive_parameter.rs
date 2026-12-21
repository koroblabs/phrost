//! `sensitive-parameter` quiet about a parameter that holds an object. See
//! [`super::object_parameter`] for why a stack trace has nothing of an object's to hide.

use expect_test::expect;

use super::*;

/// Every finding, with the parameter it is on.
fn render(source: &str) -> String {
    let issues = lint(
        source,
        "src/Widget.php",
        &[],
        None,
        LintSelection {
            on: &["sensitive-parameter".to_owned()],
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
            let end = usize::from(issue.range.end());
            format!(
                "{:?} {}: {}\n",
                issue.severity,
                issue.code,
                &source[at..end]
            )
        })
        .collect()
}

/// The shape a real project wrote: a text-substitution service injected under its own name.
#[test]
fn a_service_named_for_what_it_replaces_is_not_reported() {
    let source = "<?php\n\nuse Acme\\Text\\Token;\n\nfinal class Greeting\n{\n    public function __construct(private Token $token) {}\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// Every spelling of a type that holds an object or nothing.
#[test]
fn a_type_that_admits_only_objects_is_not_reported() {
    let source = "<?php\n\nfunction a(?Token $token): void {}\nfunction b(Token|null $secret): void {}\nfunction c(Token|false $password): void {}\nfunction d(Token&Countable $token): void {}\nfunction e((Token&Countable)|null $token): void {}\nfunction f(object $token): void {}\nfunction g(self|Token|null $token): void {}\nfunction h(Token|null|false $token): void {}\nfunction i((Token&Countable)|false|null $token): void {}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(source));
}

/// What the rule is for, untouched: anything a trace can print the value of.
#[test]
fn a_type_that_admits_a_value_is_still_reported() {
    let source = "<?php\n\nfunction a(string $password): void {}\nfunction b($token): void {}\nfunction c(Token|string $token): void {}\nfunction d(mixed $secret): void {}\nfunction e(array $secret): void {}\nfunction f(?int $token): void {}\nfunction g(callable $token): void {}\nfunction h(iterable $token): void {}\n";

    expect![[r#"
        Error sensitive-parameter: $password
        Error sensitive-parameter: $token
        Error sensitive-parameter: $token
        Error sensitive-parameter: $secret
        Error sensitive-parameter: $secret
        Error sensitive-parameter: $token
        Error sensitive-parameter: $token
        Error sensitive-parameter: $token
    "#]]
    .assert_eq(&render(source));
}
