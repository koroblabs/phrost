//! `no-global` quiet about a global the framework owns. See [`super::framework_global`].

use expect_test::{Expect, expect};

use super::*;

/// Every `no-global` finding, with the line it is on, under a framework owning `base_url` and
/// `base_path`.
fn check(source: &str, expect: Expect) {
    let issues = lint(
        source,
        "src/Logger.php",
        &[],
        None,
        LintSelection {
            on: &["no-global".to_owned()],
            framework_globals: &["base_url", "base_path"],
            ..Default::default()
        },
    );
    let rendered = issues
        .iter()
        .map(|issue| {
            let at = usize::from(issue.range.start());
            let line = source[at..].lines().next().unwrap_or_default();
            format!("{}: {line}\n", issue.code)
        })
        .collect::<String>();
    expect.assert_eq(&rendered);
}

/// A logger filling a record's host the way the framework's own does, and a test setting the
/// globals a formatter reads, then clearing them.
#[test]
fn the_frameworks_own_globals_are_not_reported() {
    check(
        r#"<?php
final class Logger
{
    public function log(): string
    {
        global $base_url;
        global $base_url, $base_path;
        return $base_url;
    }

    protected function setUp(): void
    {
        $GLOBALS['base_url'] = 'https://example.test';
        $GLOBALS["base_path"] = '/';
        $seen = isset($GLOBALS['base_url']);
    }

    protected function tearDown(): void
    {
        unset($GLOBALS['base_url'], $GLOBALS['base_path']);
    }
}
"#,
        expect![""],
    );
}

/// The project's own global, one mixed in beside the framework's, a computed key, a bare
/// `$GLOBALS` and a name the framework does not own.
#[test]
fn every_other_global_stays_reported() {
    check(
        r#"<?php
function read(string $key): mixed
{
    global $config;
    global $base_url, $config;
    $all = $GLOBALS;
    $one = $GLOBALS[$key];
    $two = $GLOBALS['base_root'];
    return $GLOBALS['config']['base_url'];
}
"#,
        expect![[r#"
            no-global: global $config;
            no-global: global $base_url, $config;
            no-global: $GLOBALS;
            no-global: $GLOBALS[$key];
            no-global: $GLOBALS['base_root'];
            no-global: $GLOBALS['config']['base_url'];
        "#]],
    );
}

/// With no framework owning anything, the framework's names are as reported as any other.
#[test]
fn without_a_framework_every_global_is_reported() {
    let issues = lint(
        "<?php\nfunction f(): void { global $base_url; }\n",
        "src/a.php",
        &[],
        None,
        LintSelection {
            on: &["no-global".to_owned()],
            ..Default::default()
        },
    );
    assert_eq!(issues.len(), 1);
}
