//! `is_a($name, Foo::class)` with no third argument accepts no class name, so on a value that can
//! only be a string -- or any other kind no object is -- it is false on every run. The mistake it
//! finds is a forgotten `true`. Quiet where a name is admitted, where the value may be an object,
//! and on `mixed`.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_name_tested_without_true_is_reported_and_an_object_is_not() {
    check_asked_for(
        r#"
//- /stubs/core.php  stub
<?php
function is_a(mixed $object_or_class, string $class, bool $allow_string = false): bool {}
function is_subclass_of(mixed $object_or_class, string $class, bool $allow_string = true): bool {}

//- /src/app.php
<?php
interface Crate {}

function pack(string $name, ?string $maybe, int $id, object $o, mixed $m, string|Crate $either, bool $allow): void
{
    echo is_a($name, Crate::class) ? 1 : 0;
    echo is_a($maybe, Crate::class, false) ? 1 : 0;
    echo is_subclass_of($id, Crate::class, false) ? 1 : 0;
    echo is_a($name, Crate::class, true) ? 1 : 0;
    echo is_subclass_of($name, Crate::class) ? 1 : 0;
    echo is_a($name, Crate::class, $allow) ? 1 : 0;
    echo is_a($o, Crate::class) ? 1 : 0;
    echo is_a($m, Crate::class) ? 1 : 0;
    echo is_a($either, Crate::class) ? 1 : 0;
}
"#,
        &["impossible-type-check"],
        expect![[r#"
            6:10-6:35 warning [impossible-type-check] this is always false: the value is string here, and is_a() accepts a class name only when its third argument allows one
            7:10-7:43 warning [impossible-type-check] this is always false: the value is ?string here, and is_a() accepts a class name only when its third argument allows one
            8:10-8:50 warning [impossible-type-check] this is always false: the value is int here, and is_subclass_of() accepts a class name only when its third argument allows one
        "#]],
    );
}
