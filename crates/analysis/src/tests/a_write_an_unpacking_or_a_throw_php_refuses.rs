//! Three more `Error`s, each certain once a value's kind or class is known, every one run against
//! PHP 8.6.1:
//!
//! * an element written into an `int`, a `float` or `true` -- `Cannot use a scalar value as an
//!   array` -- and into a string with `[]` or a key no integer reads;
//! * `...$x` of anything but an array or a `Traversable`, in a call and in a literal;
//! * `throw` of a scalar, or of an object whose class descends from no `Throwable`. A class whose
//!   whole ancestry is known settles it whether or not it is final, because nothing written in PHP
//!   implements `Throwable` except by extending `Exception` or `Error`; an interface does not.
//!
//! Quiet where PHP is: `null` and `false` become arrays (the second with a deprecation), `$s[0] =`
//! writes a character, and an object of a class with a parent nothing indexes may be anything.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_write_an_unpacking_or_a_throw_php_refuses() {
    check(
        r#"
//- /src/stubs.php
<?php
interface Throwable {}
interface Traversable {}
interface IteratorAggregate extends Traversable {}
class Exception implements Throwable {}

//- /src/dock.php
<?php

final class Cargo {}

class Manifest {}

class Lost extends Exception {}

interface Problem {}

final class Bay implements IteratorAggregate {}

class Shed extends UnknownParent {}

function load(string ...$items): int { return 0; }

function dock(int $count, float $weight, string $label, ?int $maybe, bool $flag, array $rows, iterable $each, Cargo $cargo, Bay $bay, Shed $shed): void
{
    $count['total'] = 1;
    $weight[] = 2;
    $label[] = 'x';
    $label['name'] = 'x';
    $label[0] = 'x';
    $maybe['k'] = 1;
    $flag['k'] = 1;
    $empty = null;
    $empty[] = 1;
    $no = false;
    $no[] = 1;

    load(...$count);
    load(...$label);
    load(...$cargo);
    load(...$rows);
    load(...$each);
    load(...$bay);
    load(...$shed);
    $merged = [...$weight, ...$rows];
}

function raise(string $why, Manifest $manifest, Lost $lost, Problem $problem, Shed $shed, int $which): never
{
    match ($which) {
        0 => throw $why,
        1 => throw $manifest,
        2 => throw $lost,
        3 => throw $problem,
        default => throw $shed,
    };
}
"#,
        expect![[r#"
            13:20-13:33 error [undefined-type] Undefined type UnknownParent
            19:5-19:11 error [impossible-use] a value of type int cannot have an element written: PHP throws `Cannot use a scalar value as an array`
            20:5-20:12 error [impossible-use] a value of type float cannot have an element written: PHP throws `Cannot use a scalar value as an array`
            21:5-21:11 error [impossible-use] a string cannot be appended to with `[]`: PHP throws `[] operator not supported for strings`
            22:5-22:11 error [impossible-use] a string takes a write only at a position: PHP throws `Cannot access offset of type string on string`
            26:5-26:11 warning [unused-variable] $empty is assigned and never read
            28:5-28:8 warning [unused-variable] $no is assigned and never read
            31:13-31:19 error [impossible-use] a value of type int cannot be unpacked: PHP takes only an array or a Traversable
            32:13-32:19 error [impossible-use] a value of type string cannot be unpacked: PHP takes only an array or a Traversable
            33:13-33:19 error [impossible-use] an object of Cargo cannot be unpacked: it is not a Traversable
            38:5-38:12 warning [unused-variable] $merged is assigned and never read
            38:19-38:26 error [impossible-use] a value of type float cannot be unpacked: PHP takes only an array or a Traversable
            44:20-44:24 error [impossible-use] a value of type string cannot be thrown: PHP throws only objects
            45:20-45:29 error [impossible-use] an object of Manifest cannot be thrown: it is not a Throwable
        "#]],
    );
}
