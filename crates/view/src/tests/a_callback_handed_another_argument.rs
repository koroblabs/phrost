//! A callback handed what the call wrote for another parameter.
//!
//! `@param TValue $value` beside `@param callable(TValue): mixed $callback` says the callback is
//! handed `$value` itself -- the shape of every `tap`. The template is refused in both places, so
//! the closure's parameter answered nothing and every access on it went unjudged. What is handed
//! goes in without its `null`, because the functions of this shape that are not `tap` call the
//! callback only when the value is there. A value that may be a closure producing the template
//! (`(\Closure(): T)|T`) is how a conditional call takes it, and is not read this way.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_callback_handed_another_argument() {
    check_view(
        r#"
//- /src/helpers.php
<?php
namespace Dock;

/**
 * @template TValue
 * @param  TValue  $value
 * @param  (callable(TValue): mixed)|null  $callback
 * @return TValue
 */
function hand_over($value, $callback = null) { return $value; }

/**
 * @template TValue
 * @param  (\Closure(): TValue)|TValue  $value
 * @param  callable(TValue): mixed  $callback
 */
function only_if($value, callable $callback): void {}

//- /src/Berth.php
<?php
namespace Dock;

final class Berth
{
    public function free(): bool { return true; }
}

//- /src/moor.php
<?php
namespace Dock;

function moor(Berth $berth, ?Berth $spare): void
{
    hand_over($berth, function ($one) { $o@handed@ne->free(); });
    hand_over($spare, fn ($maybe) => $m@nullable@aybe->free());
    hand_over(callback: fn ($named) => $n@named@amed->free(), value: $berth);
    only_if($berth, fn ($cond) => $c@evaluated@ond->free());
}
"#,
        &[
            Query::variable_type("what the first argument holds", "handed"),
            Query::variable_type("without the null it may hold", "nullable"),
            Query::variable_type("written by name, in any order", "named"),
            Query::variable_type("a value that may be a closure producing it", "evaluated"),
        ],
        expect![[r#"
            what the first argument holds
            - Berth
            without the null it may hold
            - Berth
            written by name, in any order
            - Berth
            a value that may be a closure producing it
            - (no type)
        "#]],
    );
}
