//! `array $tags = null`: a parameter nullable only because of its default.
//!
//! PHP 8.4 deprecated it, and a project whose oldest PHP is 8.4 or later is told so at every
//! parameter list -- a function's, a method's, a closure's, an arrow function's. A type that
//! already admits null says nothing, and neither does a project that still runs on 8.3, where the
//! form was one of two equally good spellings. A *promoted* parameter is the other rule: its
//! default is the property's, a property is never implicitly nullable, and PHP refuses the file.
//! Every line here was run against PHP 8.6 first.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for_with};

const FIXTURE: &str = r#"
//- /src/Mailer.php
<?php
namespace App;

interface Transport {}

function send(string $to, array $headers = null, ?string $from = null): void {}

final class Mailer
{
    public function __construct(private array $defaults = null) {}

    public function queue(Transport $via = null, int|string $id = null, mixed $meta = null, $raw = null): array
    {
        $filter = function (array $row = null) {};
        $label = fn (string $s = null) => $s;
        $plain = fn (string|null $s = null) => $s;

        return [$filter, $label, $plain];
    }
}
"#;

#[test]
fn on_php_8_4_an_implicitly_nullable_parameter_is_deprecated() {
    check_asked_for_with(
        FIXTURE,
        &[],
        |world| world.set_php_floor(phrost_model::PhpVersion::PHP_8_4),
        expect![[r#"
            6:33-6:41 warning [implicitly-nullable-parameter] $headers is nullable only because its default is null, which PHP 8.4 deprecated -- write the null into its type
            10:47-10:56 error [refused-declaration] Cannot use null as the default of $defaults, which its declared type does not admit
            12:37-12:41 warning [implicitly-nullable-parameter] $via is nullable only because its default is null, which PHP 8.4 deprecated -- write the null into its type
            12:61-12:64 warning [implicitly-nullable-parameter] $id is nullable only because its default is null, which PHP 8.4 deprecated -- write the null into its type
            14:35-14:39 warning [implicitly-nullable-parameter] $row is nullable only because its default is null, which PHP 8.4 deprecated -- write the null into its type
            15:29-15:31 warning [implicitly-nullable-parameter] $s is nullable only because its default is null, which PHP 8.4 deprecated -- write the null into its type
        "#]],
    );
}

#[test]
fn before_php_8_4_only_the_promoted_one_is_refused() {
    check(
        FIXTURE,
        expect![[r#"
        10:47-10:56 error [refused-declaration] Cannot use null as the default of $defaults, which its declared type does not admit
    "#]],
    );
}
