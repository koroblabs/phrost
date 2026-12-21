//! A member reached on a class nobody declares is not reached on `object`.
//!
//! A parameter typed with a class the index has never seen -- a PHPStan extension's
//! `MethodReflection`, from a PHPStan that ships only as a phar -- is an object, but not the
//! keyword: `undefined-type` names the class, and `member-on-object` repeating it on every call
//! made one missing name read as several problems. The `object` parameter beside it is the control.

use expect_test::expect;

use super::diagnostics::check_asked_for;

const FIXTURE: &str = r#"
//- /src/app.php
<?php
namespace App;

use Vendor\Reflection\Method;

function named(Method $method, ?\Vendor\Gone $gone, object $any): string
{
    $any->getName();
    $gone?->getName();
    return $method->getName();
}
"#;

#[test]
fn a_member_on_a_class_nobody_declares_is_left_to_undefined_type() {
    check_asked_for(
        FIXTURE,
        &["member-on-object"],
        expect![[r#"
            4:5-4:29 error [undefined-type] Undefined type Vendor\Reflection\Method
            6:16-6:22 error [undefined-type] Undefined type Method
            6:33-6:45 error [undefined-type] Undefined type Vendor\Gone
            8:11-8:18 warning [member-on-object] Nothing declares getName() on object, which names no class
        "#]],
    );
}
