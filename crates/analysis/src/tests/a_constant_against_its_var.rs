//! A class constant's `@var` its own value is outside: `doc-contradicts-value`.
//!
//! The tag is not read as the constant's type -- `const PAGE = 5` is an int whatever its docblock
//! says, and the value is the more precise of the two -- so this is the one question it answers:
//! whether the documentation describes a constant that exists. A value of another kind, and a value
//! a list or a range leaves out, judged with no conversion because a type is not a call.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_constant_whose_value_its_var_does_not_admit_is_reported() {
    check(
        r#"
//- /src/Quota.php
<?php
declare(strict_types=1);
namespace App;

final class Quota
{
    /** @var positive-int */
    public const DAILY = 100;

    /** @var positive-int */
    public const NONE = 0;

    /** @var 'soft'|'hard' */
    public const MODE = 'strict';

    /** @var 'soft'|'hard' */
    public const FALLBACK = 'soft';

    /** @var int<1, 12> */
    public const MONTHS = 13;

    /** @var string */
    public const LABEL = 7;

    /** @var float */
    public const RATIO = 1;

    /** @var array<string, int> */
    public const WEIGHTS = ['light' => 1, 'heavy' => 5];
}
"#,
        expect![[r#"
            11:18-11:22 warning [doc-contradicts-value] @var positive-int does not admit the constant's value 0
            14:18-14:22 warning [doc-contradicts-value] @var 'soft'|'hard' does not admit the constant's value 'strict'
            20:18-20:24 warning [doc-contradicts-value] @var int<1, 12> does not admit the constant's value 13
            23:18-23:23 warning [doc-contradicts-value] @var string does not admit the constant's value 7
        "#]],
    );
}
