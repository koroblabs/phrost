//! `no-literal-password` in a test: a value typed as a label is let through, one that looks
//! generated or chosen is not. See [`super::test_fixture`] for why the rule is not simply off there.

use expect_test::expect;

use super::*;

/// Each finding with the value it is about, so a test can say which of several lines spoke.
fn render(path: &str, source: &str) -> String {
    let issues = lint(
        source,
        path,
        &[],
        None,
        LintSelection {
            on: &["no-literal-password".to_owned()],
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

/// Labels a test writes for the credential it hands over: words, joined.
const LABELS: &str = r#"<?php

final class GatewayConfigTest
{
    public function config(): array
    {
        return [
            'password' => 'smtp-secret',
            'token' => 'hook-token',
            'secret' => 'bucket-secret',
            'password' => 'svc-pass',
            'password' => 'secret',
            'api_key' => 'staging.key_1',
            'secret' => '1234',
            'client_secret' => 'client-secret-12345',
        ];
    }
}
"#;

#[test]
fn a_label_in_a_test_is_not_a_credential() {
    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(
        "modules/gateway/tests/src/Unit/GatewayConfigTest.php",
        LABELS,
    ));
}

/// The control: the same lines outside a test are reported, every one -- so the silence above is
/// the test directory at work and not some other rule.
#[test]
fn the_same_labels_outside_a_test_are_reported() {
    expect![[r#"
        no-literal-password: 'password' => 'smtp-secret',
        no-literal-password: 'token' => 'hook-token',
        no-literal-password: 'secret' => 'bucket-secret',
        no-literal-password: 'password' => 'svc-pass',
        no-literal-password: 'password' => 'secret',
        no-literal-password: 'api_key' => 'staging.key_1',
        no-literal-password: 'secret' => '1234',
        no-literal-password: 'client_secret' => 'client-secret-12345',
    "#]]
    .assert_eq(&render("modules/gateway/src/GatewayConfig.php", LABELS));
}

/// What a real key or a chosen password looks like stays reported in a test: a pasted key is the
/// way a secret most often reaches a repository, and a test is where it gets pasted.
#[test]
fn a_generated_or_chosen_value_in_a_test_is_still_reported() {
    let source = r#"<?php

final class GatewayConfigTest
{
    public function config(): array
    {
        return [
            'api_key' => 'AKIAJ7QX2EXAMPLEKEY9',
            'secret' => 'sk_live_51Hc8f2GxkPq0aZ7r',
            'token' => '9e107d9d372bb6826bd81d3542a419d6',
            'password' => 'Hunter2024!',
            'api_key' => '3f2b9c1e-7a4d-4e8b-9c6f-1d2e3f4a5b6c',
        ];
    }
}
"#;
    expect![[r#"
        no-literal-password: 'api_key' => 'AKIAJ7QX2EXAMPLEKEY9',
        no-literal-password: 'secret' => 'sk_live_51Hc8f2GxkPq0aZ7r',
        no-literal-password: 'token' => '9e107d9d372bb6826bd81d3542a419d6',
        no-literal-password: 'password' => 'Hunter2024!',
        no-literal-password: 'api_key' => '3f2b9c1e-7a4d-4e8b-9c6f-1d2e3f4a5b6c',
    "#]]
    .assert_eq(&render("tests/Feature/GatewayConfigTest.php", source));
}

/// Symfony's `Tests/` directory, whose fixtures are not `*Test.php`.
#[test]
fn a_capitalised_tests_directory_is_a_test() {
    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(
        "src/Symfony/Component/Gateway/Tests/Fixtures/GatewayConfig.php",
        LABELS,
    ));
}

/// PHPUnit's own naming marks a test outside a `tests` directory too.
#[test]
fn a_test_class_is_a_test_wherever_it_lives() {
    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render("src/Gateway/GatewayConfigTest.php", LABELS));
}

/// A credentials document a test stores whole is judged by what it holds under a credential's name.
#[test]
fn a_json_document_of_labels_in_a_test_is_not_a_credential() {
    let source = r#"<?php

final class VaultClientTest
{
    private ?string $secret = '{"username":"svc-user","password":"old-pass","changed_at":1760000000}';
}
"#;
    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render("tests/VaultClientTest.php", source));
}

/// And a document holding a real-looking key is reported like the key would be.
#[test]
fn a_json_document_holding_a_generated_key_in_a_test_is_reported() {
    let source = r#"<?php

final class VaultClientTest
{
    private ?string $secret = '{"username":"svc-user","api_key":"sk_live_51Hc8f2GxkPq0aZ7r"}';
}
"#;
    expect![[r#"
        no-literal-password: $secret = '{"username":"svc-user","api_key":"sk_live_51Hc8f2GxkPq0aZ7r"}';
    "#]]
    .assert_eq(&render("tests/VaultClientTest.php", source));
}
