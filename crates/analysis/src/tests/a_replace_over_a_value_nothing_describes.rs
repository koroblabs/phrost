//! A runtime replace function asked about a value nothing describes answers `mixed`, not a union of
//! its branches.
//!
//! `($subject is string ? string|null : array<K, string>|null)` over a `mixed` subject is either
//! branch, and the union says so -- but every check reads a union as a claim that each operand
//! happens, so `strlen()` of it reported an array nothing suggested. PHPStan's own extensions give
//! that family a benevolent union for the same subject. A project's function declared the same way
//! keeps the plain union, which is what PHPStan gives it too.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_runtime_replace_over_an_unknown_subject_claims_nothing() {
    check(
        r#"
//- /stubs/pcre.php  stub
<?php
/**
 * @return ($subject is string ? string|null : array<array-key, string>|null)
 */
function preg_replace(string|array $pattern, string|array $replacement, string|array $subject): string|array|null {}

function strlen(string $string): int {}

//- /src/app.php
<?php
declare(strict_types=1);

/**
 * @return ($subject is string ? string|null : array<array-key, string>|null)
 */
function own_replace(string $pattern, string|array $subject): string|array|null {}

function run(array $export, string $key, string $known): void
{
    $value = $export[$key];
    if ($digits = preg_replace('/\D/', '', $value)) {
        strlen($digits);
    }
    if ($kept = preg_replace('/\D/', '', $known)) {
        strlen($kept);
    }
    if ($own = own_replace('/\D/', $value)) {
        strlen($own);
    }
}
"#,
        expect![[r#"
            19:16-19:20 error [incompatible-argument] $string takes string, and this is non-falsy-string|array<int|string, string>
        "#]],
    );
}
