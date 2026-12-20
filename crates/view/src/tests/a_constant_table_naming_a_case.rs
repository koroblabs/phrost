//! A constant table whose rows name an enum's case or another class's constant holds what each row
//! names, read off the parts its declaration stored: destructuring a row of `self::ROWS` in a
//! `foreach` gives its string and its case, where the settled reading made every row `array` and
//! both locals nothing. Relative names mean the declaring class, `parent::` its parent.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn each_row_holds_what_it_names() {
    check_view(
        r#"
//- /src/Palette.php
<?php
namespace App;

enum Shade { case Dark; case Light; }

class Base
{
    public const LIMIT = 10;
}

final class Palette extends Base
{
    private const array ROWS = ['ink' => ['K01', Shade::Dark], 'paper' => ['P02', Shade::Light]];
    private const CEILING = parent::LIMIT;
    private const PAIR = [self::CEILING, Base::LIMIT];

    public function paint(): void
    {
        foreach (self::ROWS as $name => [$code, $shade]) {
            $co@code@de;
            $sh@shade@ade;
            $na@name@me;
        }
        $ceiling = self::CEILING;
        $ce@ceiling@iling;
        $pair = self::PAIR;
        $pa@pair@ir;
        $ink = self::ROWS['ink'][1];
        $in@ink@k;
    }
}
"#,
        &[
            Query::variable_type("a row's first value", "code"),
            Query::variable_type("a row's case", "shade"),
            Query::variable_type("the table's key", "name"),
            Query::variable_type("a constant naming the parent's", "ceiling"),
            Query::variable_type("a list of two constants", "pair"),
            Query::variable_type("one row's case by key", "ink"),
        ],
        expect![[r#"
            a row's first value
            - non-falsy-string
            a row's case
            - Shade
            the table's key
            - non-falsy-string
            a constant naming the parent's
            - int
            a list of two constants
            - array{0: int, 1: int}
            one row's case by key
            - Shade
        "#]],
    );
}
