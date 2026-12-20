//! A class constant whose value is too long for a hover card, and writes no type.
//!
//! The card shows a short value as written and drops a long one, which left a lookup table's card
//! saying its name and nothing else. What the value holds goes where a typed constant writes its
//! type -- and that is where a reader sees that PHP stored `'1' => ...` under the integer key `1`,
//! the reason a parameter declared `array<string, string>` refuses half of the table.

use expect_test::expect;

use crate::tests::{Query, check};

#[test]
fn a_long_untyped_constant_shows_what_its_value_holds() {
    check(
        r#"
//- /src/Plan.php
<?php
namespace App;

class Plan
{
    public const SHORT = ['basic' => 'Basic'];
    public const TERMS = [
        'monthly' => ['one' => 'One month', 'three' => 'Three months'],
        'yearly' => ['1' => 'One year', '2' => 'Two years'],
    ];
    public const int TYPED = 3;

    public function run(): void
    {
        echo self::SH@short@ORT, self::TE@terms@RMS;
    }
}
"#,
        &[
            Query::hover("short enough to show as written", "short"),
            Query::hover("too long, so its type, without refinements", "terms"),
        ],
        expect![[r#"
            short enough to show as written
            - code: <?php
            namespace App;

            class Plan
            {
                public const SHORT = ['basic' => 'Basic']
            }
            too long, so its type, without refinements
            - code: <?php
            namespace App;

            class Plan
            {
                public const array{
                    monthly: array<string, string>,
                    yearly: array<int, string>
                } TERMS
            }
        "#]],
    );
}
