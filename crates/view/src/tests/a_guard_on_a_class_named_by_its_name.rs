//! A guard on a static property or a static call reaches the same member written the same way.
//!
//! A written class name is an occurrence, and a path that held the occurrence never compared equal
//! to the next one: `self::$current !== null` narrowed the read below it and `Shelf::$current !==
//! null` did not. The class is rooted at the first name written the same way in the same
//! namespace, which resolves to the same class by construction.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_class_written_by_name_is_one_slot_across_its_occurrences() {
    check_view(
        r#"
//- /src/Shelf.php
<?php
namespace App;

class Shelf
{
    public static ?Shelf $current = null;

    public static function byCode(string $code): ?Shelf { return null; }
}

//- /src/Lister.php
<?php
namespace App;

final class Lister
{
    public function show(string $code): void
    {
        if (Shelf::$current !== null) {
            $p = Shelf::$current;
            $p@property@;
        }
        if (Shelf::byCode($code) !== null) {
            $c = Shelf::byCode($code);
            $c@call@;
        }
        if (Shelf::byCode($code) !== null) {
            $o = Shelf::byCode($code . '-x');
            $o@other@;
        }
        if (\App\Shelf::$current !== null) {
            $q = Shelf::$current;
            $q@spelled@;
        }
    }
}
"#,
        &[
            Query::variable_type("static property", "property"),
            Query::variable_type("static call, same argument", "call"),
            Query::variable_type("static call, another argument", "other"),
            Query::variable_type("written another way", "spelled"),
        ],
        expect![[r#"
            static property
            - Shelf
            static call, same argument
            - Shelf
            static call, another argument
            - ?Shelf
            written another way
            - ?Shelf
        "#]],
    );
}
