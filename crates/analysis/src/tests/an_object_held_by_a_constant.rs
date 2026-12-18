//! A global constant initialised with `new` holds that class, so a write through it is judged
//! like any other: a writable property takes what it declares, and a readonly one is closed to a
//! write from outside the class -- `DEFAULTS->id = 2` is the same fatal as `$settings->id = 2`.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_write_through_a_constant_object_is_judged_by_the_property() {
    check(
        r#"
//- /src/app.php
<?php
namespace App;

final class Settings
{
    public int $timeout = 10;
    public readonly int $id;

    public function __construct()
    {
        $this->id = 1;
    }
}

const DEFAULTS = new Settings();

DEFAULTS->timeout = 30;
DEFAULTS->timeout = 'bad';
DEFAULTS->id = 2;
"#,
        expect![[r#"
            18:21-18:26 error [incompatible-assignment] App\Settings::$timeout takes int, and this is non-falsy-string
            19:1-19:13 error [readonly-write] Cannot write readonly App\Settings::$id from outside the class that declares it
        "#]],
    );
}
