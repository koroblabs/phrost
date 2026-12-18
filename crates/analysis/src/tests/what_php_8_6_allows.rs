//! Two declarations PHP 8.6 changed, read against the oldest PHP the project runs on.
//!
//! A `readonly` property may declare a default from 8.6, and the default is then the initialising
//! write: a second one, the constructor's included, is refused. And `#[\Override]` may sit on a
//! class constant or an enum case, under the method's rule: something above has to declare a
//! constant of that name, and an enum case replaces an interface's constant. Before 8.6 the first
//! is the old fatal and the second a sentence about attribute targets this does not say.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for_with};

const FIXTURE: &str = r#"
//- /src/stubs.php
<?php
#[\Attribute]
final class Override {}

//- /src/app.php
<?php
namespace App;

interface HasCode
{
    public const string CODE = 'base';
    public const FLAG = null;
}

class Kept implements HasCode
{
    #[\Override]
    public const string CODE = 'child';
    #[\Override]
    public const string OTHER = 'x';
}

enum Kind implements HasCode
{
    #[\Override]
    case FLAG;
    #[\Override]
    case UNKNOWN;
}

final class Config
{
    public readonly int $timeout = 30;
    public readonly int $retries;

    public function __construct()
    {
        $this->timeout = 60;
        $this->retries = 3;
    }
}
"#;

#[test]
fn on_php_8_6_a_default_initialises_and_a_constant_may_override() {
    check_asked_for_with(
        FIXTURE,
        &[],
        |world| world.set_php_floor(phrost_model::PhpVersion::PHP_8_6),
        expect![[r#"
            15:25-15:30 error [nothing-to-override] OTHER is #[\Override] and nothing above it declares that constant
            23:10-23:17 error [nothing-to-override] UNKNOWN is #[\Override] and nothing above it declares that constant
            33:9-33:23 error [readonly-write] Cannot write readonly App\Config::$timeout again -- its default already initialised it
        "#]],
    );
}

#[test]
fn before_php_8_6_a_readonly_default_is_refused() {
    check(
        FIXTURE,
        expect![[r#"
        28:25-28:33 error [refused-declaration] readonly $timeout cannot have a default value
    "#]],
    );
}
