//! `no-literal-password` narrowed to values that could plausibly be a credential.
//!
//! mago's rule matches on a *name* -- `password`, `token`, `secret`, `api_key` by suffix -- and asks
//! almost nothing of the *value*: any literal longer than two characters, quotes included, counts.
//! Hand-audited against a real Drupal project (see [`super::is_credential_shaped`]'s doc comment
//! for the measured counts), six of twenty-one findings held a value that was never a credential,
//! and the report that started this file -- `private string $secret = 'x';` -- is a seventh shape
//! none of the six measured ones cover. Each test below is one of those shapes as a minimal file,
//! plus two regression guards proving the rule still fires on an actual credential.

use expect_test::expect;

use super::*;

fn security_findings(source: &str) -> Vec<LintIssue> {
    lint(
        source,
        "src/Runner.php",
        &[],
        None,
        LintSelection {
            categories: &[LintCategory::Security],
            ..Default::default()
        },
    )
}

/// Renders the whole result, not a substring of it: an empty vector renders as `no findings`, so a
/// test that expects silence and gets one item still fails on content, not just on `.is_empty()`.
fn render(issues: &[LintIssue]) -> String {
    if issues.is_empty() {
        return "no findings\n".to_owned();
    }
    issues
        .iter()
        .map(|issue| format!("{:?} {}: {}\n", issue.severity, issue.code, issue.message))
        .collect()
}

/// The exact report that started this audit. `'x'` shares none of the six measured shapes below --
/// it is not a sentence, not a route, not a type name, not self-referential -- so it needs its own
/// test: a value too short to be a real password, token, secret, or key.
#[test]
fn a_placeholder_one_character_long_is_not_a_credential() {
    let source = "<?php\n\nfinal class Runner\n{\n    private string $secret = 'x';\n}\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A schema mapping field names to their own PHP type. `'access_token' => 'string'` names a type,
/// not a value -- and it is exactly what the class constant in `app_core/src/Bureau/AccessToken.php`
/// does on the real project.
#[test]
fn a_schemas_type_name_is_not_a_credential() {
    let source = r#"<?php

final class AccessToken
{
    public const array SCHEMA = [
        'access_token' => 'string',
    ];
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// An attribute-casting map. `'password' => 'hashed'` says how the field is stored, and it is the
/// first thing a fresh Laravel application's `User` model declares -- the one finding a new install
/// got.
#[test]
fn a_casting_maps_type_name_is_not_a_credential() {
    let source = r#"<?php

final class User
{
    protected function casts(): array
    {
        return [
            'password' => 'hashed',
            'api_token' => 'encrypted:array',
        ];
    }
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A route table. `'resetPassword' => '/secure/reset/password'` is where a request goes, not a
/// password -- the shape measured in `app_core/src/Bureau/BureauClient.php`.
#[test]
fn a_url_route_is_not_a_credential() {
    let source = r#"<?php

final class BureauClient
{
    private const array ENDPOINTS = [
        'resetPassword' => '/secure/reset/password',
    ];
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A pointer to a secret store, not the secret -- `$data['clientSecret'] = 'vault/path/to/it'`
/// in `app_sanctions/tests/src/Unit/RiskConfigTest.php`, reached through the assignment/array-index
/// path rather than an array literal, so it covers a different code path than the schema and route
/// cases above.
#[test]
fn a_secret_store_pointer_is_not_a_credential() {
    let source = "<?php\n\n$data['clientSecret'] = 'vault/path/to/it';\n";

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A key-to-key lookup table that happens to repeat its own name -- `'password' => 'password'` in
/// `app_core/src/PaymentGateway/PaymentGatewayManager.php`, mapping a display name to the Drupal
/// config key that holds the real value.
#[test]
fn a_value_identical_to_its_own_name_is_not_a_credential() {
    let source = r#"<?php

function payment_gateway_settings(): array
{
    return [
        'password' => 'password',
    ];
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// An error-response key -- `['token' => 'Missing required parameter.']` in
/// `wh_consent_tracker/.../ConsentResource.php` -- names the missing parameter, and does not store
/// one. A sentence (it contains a space) is the tell.
#[test]
fn a_sentence_is_not_a_credential() {
    let source = r#"<?php

function fail(): array
{
    return ['token' => 'Missing required parameter.'];
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// Regression guard: narrowing the rule must not turn it off. A property actually holding something
/// password-shaped is still reported.
#[test]
fn an_actual_looking_secret_is_still_reported() {
    let source =
        "<?php\n\nfinal class Runner\n{\n    private string $secret = 'Sup3rSecretValue!42';\n}\n";

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// Regression guard for the other code path: a real credential assigned through an array index,
/// the same shape as `docroot/sites/default/default.settings.local.php`'s hardcoded passwords.
#[test]
fn an_actual_looking_secret_assigned_by_array_index_is_still_reported() {
    let source = "<?php\n\n$settings['password'] = 'NorthwindBeta7';\n";

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// Regression guard for the narrowing that nearly went in blanket. base64 and bcrypt both put `/`
/// in their alphabets, so "the value contains a slash" -- which is what suppresses the route two
/// tests up -- would have thrown away the encoded secrets this rule is most worth having for, and
/// thrown them away silently. A path is a slash-separated run of lowercase words; a token carries
/// capitals or digits.
#[test]
fn a_base64_secret_with_a_slash_in_it_is_still_reported() {
    let source =
        "<?php\n\nfinal class Runner\n{\n    private string $apiSecret = 'aB3/xY9zQ1wK+7t=';\n}\n";

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A translation catalog names the field in every language it ships, so `'password'` beside
/// `'contraseña'` or `'密码'` is a label for a form, not a value of one. No generated credential
/// holds a letter outside ASCII.
#[test]
fn a_word_of_another_language_is_not_a_credential() {
    let source = r#"<?php

return [
    'attributes' => [
        'password' => 'contraseña',
        'current_password' => '当前密码',
    ],
];
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// Validation rules say what a submitted password must look like: lowercase rule names between
/// pipes, which is not a shape a generated credential takes.
#[test]
fn a_list_of_validation_rules_is_not_a_credential() {
    let source = r#"<?php

final class SignUp
{
    public function rules(): array
    {
        return [
            'password' => 'required|string|min:12|confirmed',
        ];
    }
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// The two new shapes stop where a credential could begin: a pipe beside a capital or a digit, and
/// a single lowercase word, are both shapes a password can have.
#[test]
fn a_pipe_in_a_real_looking_secret_and_a_single_word_are_still_reported() {
    let source = r#"<?php

$fixture = [
    'secret' => 'kq9|Zt7mWp',
    'password' => 'marigold',
];
"#;

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A message catalog in a language whose word for the field is ASCII. The value alone cannot be told
/// from a weak password; the file can, because it is one returned array of strings, most of them
/// sentences.
#[test]
fn an_entry_in_a_table_of_messages_is_not_a_credential() {
    let source = r#"<?php

return [
    'failed' => 'Diese Kombination aus Zugangsdaten wurde nicht gefunden.',
    'throttle' => 'Zu viele Versuche. Bitte in :seconds Sekunden erneut versuchen.',
    'password' => 'Kennwort',
    'fields' => [
        'forgot_password' => '忘记密码?',
        'api_token' => 'API-Schlüssel',
        'current_password' => 'Aktuelles Kennwort',
    ],
];
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// A configuration file is not a catalog however it is laid out: it reads the environment, and a
/// table of settings is single words rather than sentences. Both still report the secret.
#[test]
fn a_secret_in_a_configuration_file_is_still_reported() {
    let reads_the_environment = r#"<?php

return [
    'name' => env('APP_NAME', 'Ledger'),
    'description' => 'The books of the small shop on the corner.',
    'mail_password' => 'Ledger2026!',
];
"#;
    let a_table_of_settings = r#"<?php

return [
    'driver' => 'smtp',
    'host' => 'mail.example.test',
    'password' => 'Ledger2026!',
];
"#;

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(
        &[reads_the_environment, a_table_of_settings]
            .into_iter()
            .map(|source| render(&security_findings(source)))
            .collect::<String>(),
    );
}

/// What the three narrowings above must not reach: letters outside ASCII beside a digit or a symbol,
/// a password with digits in a file of mostly sentences, a key whose rule-like argument has
/// capitals, and lowercase words between pipes that name no rule.
#[test]
fn a_password_the_narrowings_resemble_is_still_reported() {
    let sources = [
        "<?php\n\n$password = 'Grüße2024!';\n",
        r#"<?php

return [
    'from_name' => 'Ledger Support',
    'subject' => 'Your monthly invoice',
    'password' => 'Ledger2026!',
];
"#,
        "<?php\n\n$fixture = ['secret' => 'hmac:Kx9fQ2pL8vR3|v:1'];\n",
        "<?php\n\n$fixture = ['password' => 'correct|horse|battery|staple'];\n",
    ];

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(
        &sources
            .into_iter()
            .map(|source| render(&security_findings(source)))
            .collect::<String>(),
    );
}

/// A placeholder, an entity tag and a password's hash: none of them is a credential, and each was
/// reported on a Laravel application's tests and factories.
#[test]
fn a_placeholder_a_quoted_tag_and_a_hash_are_not_credentials() {
    let source = r#"<?php

function fixtures(): array
{
    return [
        'services.weather_api_key' => 'api_key',
        'client_secret' => 'dummy',
        'sync_token' => '"0042-feed7"',
        'reset_token' => 'required',
        'password' => '$2y$12$WAYSE1/.81VXhNQdPoZUee0WqGCD.ODRdE.UfyfZWTK9L2WCHEePS',
        'admin_password' => '$argon2id$v=19$m=65536,t=4,p=1$dXNnbkMzcnlqY09manVBTw$uykrP78iTOajqHIiLlzdoF1QeN2ksMRqeeoB9/a25Ng',
    ];
}
"#;

    expect![[r#"
        no findings
    "#]]
    .assert_eq(&render(&security_findings(source)));
}

/// And what a test signs in with is still a literal password, a placeholder word inside it or not.
#[test]
fn a_fixtures_password_is_still_reported_beside_them() {
    let source = r#"<?php

function sign_in(): array
{
    return [
        'password' => 'Password$123',
        'current_password' => 'harbor-light',
        'db_password' => 'secret',
        'admin_password' => 'changeme',
        'jwt_secret' => 'secret',
        'root_password' => 'root',
        'staging_password' => 'test',
        'api_secret' => '"Tr0ub4dor-3xyz"',
    ];
}
"#;

    expect![[r#"
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
        Error no-literal-password: Literal passwords or sensitive data should not be stored in code.
    "#]]
    .assert_eq(&render(&security_findings(source)));
}
