//! An array or an object as an operand of arithmetic: `Unsupported operand types`, a `TypeError`.
//!
//! Run against PHP 8.6.1 for `+`, `-`, `*`, `/`, `**`, a sign, the compound assignments and
//! `++`/`--` (`Cannot increment array`). `+` joins two arrays and is refused only beside a scalar or
//! a null. An object is refused whatever its class declares -- a class written in PHP cannot overload
//! an operator -- except `GMP`, `BcMath\Number` and `FFI\CData`, which do, and `Stringable`, which
//! one of them is. Quiet for a value that may be null, a union, `mixed` and `iterable`.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn an_array_or_an_object_in_arithmetic_is_refused() {
    check(
        r#"
//- /src/stubs.php
<?php
final class GMP {}
interface Stringable {}
function json_encode(mixed $value): string|false {}

//- /src/scale.php
<?php

final class Weight {}

interface Reading {}

enum Unit
{
    case Kg;
}

/** @param array<string, int> $totals */
function tally(array $totals, array $more, ?array $maybe, Weight $w, Reading $r, Unit $u, GMP $big, Stringable $s, int $n, mixed $any, iterable $rows, string|array $either): string
{
    $joined = $totals + $more;
    $plus = $totals + 1;
    $minus = $totals - $n;
    $times = $n * $totals;
    $negated = -$totals;
    $nullable = $maybe + 1;
    $weighed = $w + 1;
    $read = $r * 2;
    $unit = $u / 2;
    $huge = $big + 1;
    $string = $s + 1;
    $unknown = $totals + $any;
    $iterated = $rows + 1;
    $union = $either + 1;
    $more += ['net' => 1];
    $totals += 5;
    $w++;
    $count = 0;
    $count++;
    $list = [1];
    $list--;
    $nothing = $more + null;
    return json_encode([$joined, $plus, $minus, $times, $negated, $nullable, $weighed, $read, $unit, $huge, $string, $unknown, $iterated, $union, $nothing]);
}
"#,
        expect![[r#"
            16:13-16:20 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            17:14-17:21 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            18:19-18:26 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            19:17-19:24 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            21:16-21:18 error [impossible-use] an object of Weight cannot be an operand of arithmetic: PHP throws `Unsupported operand types`
            22:13-22:15 error [impossible-use] an object of Reading cannot be an operand of arithmetic: PHP throws `Unsupported operand types`
            23:13-23:15 error [impossible-use] an object of Unit cannot be an operand of arithmetic: PHP throws `Unsupported operand types`
            30:5-30:12 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            31:5-31:7 error [impossible-use] an object of Weight cannot be an operand of arithmetic: PHP throws `Unsupported operand types`
            35:5-35:10 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            36:16-36:21 error [impossible-use] an array cannot be an operand of arithmetic here: PHP throws `Unsupported operand types`
            37:12-37:157 warning [possibly-false-return] string|false returned where string is declared
        "#]],
    );
}
