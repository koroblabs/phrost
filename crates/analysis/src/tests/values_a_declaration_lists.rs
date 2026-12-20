//! A docblock listing the values it takes -- `'sea'|'road'`, `1|2|3` -- read the way PHP runs it.
//!
//! Each value is a type of its own, so a comparison that failed takes exactly that value out
//! (`$mode === 'sea'` and `return` leaves `'road'`), and a literal argument the list does not hold
//! is a value the declaration refuses. Before, every value folded into the refinement its text holds
//! and `'sea'|'road'|int` minus `'sea'` and `'road'` was still `non-falsy-string|int`.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_value_a_comparison_ruled_out_is_gone_from_the_list() {
    check(
        r#"
//- /src/Freight.php
<?php
declare(strict_types=1);
namespace App;

function weight(int $kilograms): int
{
    return $kilograms;
}

final class Freight
{
    /** @param 'sea'|'road'|int $route */
    public function byIdentity(string|int $route): int
    {
        if ($route === 'sea' || $route === 'road') {
            return 0;
        }
        return weight($route);
    }

    /** @param 'sea'|'road'|int $route */
    public function byLooseInequality(string|int $route): int
    {
        if ($route != 'sea' && $route != 'road') {
            return weight($route);
        }
        return 0;
    }

    /** @param 'sea'|'road'|int $route */
    public function byMatch(string|int $route): int
    {
        return match ($route) {
            'sea', 'road' => 0,
            default => weight($route),
        };
    }

    /** @param 'sea'|'road'|int $route */
    public function bySwitch(string|int $route): int
    {
        switch ($route) {
            case 'sea':
            case 'road':
                return 0;
        }
        return weight($route);
    }

    /** @param 'sea'|'road'|int $route */
    public function oneOfTwo(string|int $route): int
    {
        if ($route === 'sea') {
            return 0;
        }
        return weight($route);
    }
}
"#,
        expect![[r#"
            56:23-56:29 error [incompatible-argument] $kilograms takes int, and this may be 'road'
        "#]],
    );
}

/// A `case` that ends in `break` reaches the line after the switch, so its value is not ruled out
/// there -- and neither is one whose arms fall off the end.
#[test]
fn a_case_that_breaks_out_of_the_switch_rules_nothing_out() {
    check(
        r#"
//- /src/Freight.php
<?php
declare(strict_types=1);
namespace App;

function weight(int $kilograms): int
{
    return $kilograms;
}

/** @param 'sea'|'road'|int $route */
function weigh(string|int $route): int
{
    switch ($route) {
        case 'sea':
            return 0;
        case 'road':
            echo 'by road';
            break;
    }
    return weight($route);
}
"#,
        expect![[r#"
            20:19-20:25 error [incompatible-argument] $kilograms takes int, and this may be 'road'
        "#]],
    );
}

#[test]
fn a_literal_none_of_the_listed_values_is_refused() {
    check(
        r#"
//- /src/Shipping.php
<?php
declare(strict_types=1);
namespace App;

/** @param 'sea'|'road' $route */
function ship(string $route): void {}

/** @param 1|2|3 $priority */
function rank(int $priority): void {}

/** @param 'sea'|'road' $route */
function plan(string $route, string $other): void
{
    ship('road');
    rank(2);
    ship($route);
    ship('air');
    rank(7);
    ship($other);
}
"#,
        expect![[r#"
            17:10-17:15 error [incompatible-argument] $route takes 'sea'|'road', and this is 'air'
            18:10-18:11 error [incompatible-argument] $priority takes 1|2|3, and this is 7
            19:10-19:16 error [incompatible-argument] $route takes 'sea'|'road', and this is string
        "#]],
    );
}

/// Without strict types a string spelling a number converts to an int on the way in, so `'2'` may
/// arrive as `2` and is not refused for being a string. A value of its own kind still is.
#[test]
fn a_literal_that_may_convert_into_a_listed_value_is_not_refused_in_weak_mode() {
    check(
        r#"
//- /src/Shipping.php
<?php
namespace App;

/** @param 1|2|3 $priority */
function rank(int $priority): void {}

function plan(): void
{
    rank('2');
    rank(9);
}
"#,
        expect![[r#"
            10:10-10:11 error [incompatible-argument] $priority takes 1|2|3, and this is 9
        "#]],
    );
}

/// The list beside a `string` hint is the contract, not a comment competing with it: a plain string
/// returned is reported against the list, and a value narrowed to one of them is handed on.
#[test]
fn a_list_of_values_beside_a_hint_is_what_the_declaration_promises() {
    check(
        r#"
//- /src/Levels.php
<?php
declare(strict_types=1);
namespace App;

final class Levels
{
    /** @var list<string> */
    private array $names = ['debug', 'notice'];

    /** @return 'debug'|'notice' */
    public function at(int $index): string
    {
        return $this->names[$index];
    }

    /** @param 'debug'|'notice' $level */
    public function quieter(string $level): string
    {
        if ($level === 'debug') {
            return 'debug';
        }
        return $this->onlyNotice($level);
    }

    /** @param 'notice' $level */
    private function onlyNotice(string $level): string
    {
        return $level;
    }
}
"#,
        expect![[r#"
            13:16-13:36 error [incompatible-return] Cannot return string where 'debug'|'notice' is declared
        "#]],
    );
}

/// `@phpstan-assert-if-true 'sea'|'road' $route` on a method of another file: past the guard the
/// value is one of the two, as the tag says, rather than the `?string` it was before it.
#[test]
fn an_assertion_listing_values_narrows_to_them() {
    check(
        r#"
//- /src/Routes.php
<?php
declare(strict_types=1);
namespace App;

final class Routes
{
    /**
     * @param mixed $route
     * @phpstan-assert-if-true 'sea'|'road' $route
     */
    public static function known($route): bool
    {
        return $route === 'sea' || $route === 'road';
    }
}

//- /src/Planner.php
<?php
declare(strict_types=1);
namespace App;

/** @param 'sea'|'road' $route */
function ship(string $route): void {}

function plan(?string $route): void
{
    if (Routes::known($route)) {
        ship($route);
    }
    ship($route);
}
"#,
        expect![[r#"
            13:10-13:16 warning [possibly-null-argument] $route takes 'sea'|'road', and this may be null
        "#]],
    );
}
