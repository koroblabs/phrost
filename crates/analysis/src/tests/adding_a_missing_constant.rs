//! The class constant or enum case an access reaches for, declared where it is missing.

use expect_test::{Expect, expect};

use super::actions_across_files;

fn check(fixture: &str, expect: Expect) {
    actions_across_files::check_across(fixture, "here", "Add ", expect);
}

#[test]
fn a_constant_of_the_classs_own_is_private_and_follows_the_last_one() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

final class Parcel
{
    public const SMALL = 1;
    public const LARGE = 2; // by courier

    public function size(): mixed
    {
        return self::MED@here@IUM;
    }
}
"#,
        expect![[r#"
            - Add constant MEDIUM to Parcel
                in src/Parcel.php:
                | ····public const LARGE = 2; // by courier
                | ····private const MEDIUM = '';
        "#]],
    );
}

#[test]
fn a_constant_reached_from_outside_is_public_and_goes_first() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

final class Parcel
{
    private int $weight = 0;
}

//- /src/Courier.php
<?php
namespace App;

final class Courier
{
    public function weigh(): string
    {
        return Parcel::UN@here@IT;
    }
}
"#,
        expect![[r#"
            - Add constant UNIT to Parcel
                in src/Parcel.php:
                | {
                | ····public const UNIT = '';
                |
                | ····private int $weight = 0;
        "#]],
    );
}

#[test]
fn an_empty_class_opens_to_hold_it() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

final class Parcel {}

function unit(): string
{
    return Parcel::UN@here@IT;
}
"#,
        expect![[r#"
            - Add constant UNIT to Parcel
                in src/Parcel.php:
                | final class Parcel {
                | ····public const UNIT = '';
                | }
        "#]],
    );
}

#[test]
fn a_pure_enum_gets_a_case_after_the_last_one() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Suit.php
<?php
namespace App;

enum Suit
{
    case Hearts;
    case Spades;

    public function trump(): self
    {
        return self::Cl@here@ubs;
    }
}
"#,
        expect![[r#"
            - Add case Clubs to Suit
                in src/Suit.php:
                | ····case Spades;
                | ····case Clubs;
        "#]],
    );
}

#[test]
fn a_string_case_is_spelled_as_the_others_are() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Shade.php
<?php
namespace App;

enum Shade: string
{
    case Red = 'RED';
    case Blue = 'BLUE';
}

function pick(): Shade
{
    return Shade::Gr@here@een;
}
"#,
        expect![[r#"
            - Add case Green to Shade
                in src/Shade.php:
                | ····case Blue = 'BLUE';
                | ····case Green = 'GREEN';
                | }
        "#]],
    );
}

#[test]
fn a_string_case_with_no_pattern_to_follow_is_snake_cased() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Shade.php
<?php
namespace App;

enum Shade: string
{
    case Red = 'r';
}

function pick(): Shade
{
    return Shade::DarkGr@here@een;
}
"#,
        expect![[r#"
            - Add case DarkGreen to Shade
                in src/Shade.php:
                | ····case Red = 'r';
                | ····case DarkGreen = 'dark_green';
                | }
        "#]],
    );
}

#[test]
fn an_int_case_takes_the_next_number() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Rank.php
<?php
namespace App;

enum Rank: int
{
    case Jack = 0x0B;
    case Ace = 14;
    case Two = 2;
}

function pick(): Rank
{
    return Rank::Que@here@en;
}
"#,
        expect![[r#"
            - Add case Queen to Rank
                in src/Rank.php:
                | ····case Two = 2;
                | ····case Queen = 15;
                | }
        "#]],
    );
}

#[test]
fn an_int_case_beside_a_computed_value_is_not_offered() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Rank.php
<?php
namespace App;

enum Rank: int
{
    case Jack = 10 + 1;
}

function pick(): Rank
{
    return Rank::Que@here@en;
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn a_value_another_case_holds_is_not_offered() {
    check(
        r#"
//- /php/enums.php
<?php
interface UnitEnum {}
interface BackedEnum extends UnitEnum {}
//- /src/Shade.php
<?php
namespace App;

enum Shade: string
{
    case Crimson = 'red';
}

function pick(): Shade
{
    return Shade::R@here@ed;
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn an_interface_is_left_alone() {
    check(
        r#"
//- /src/Sized.php
<?php
namespace App;

interface Sized {}

function unit(): string
{
    return Sized::UN@here@IT;
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn a_constant_the_file_asks_about_is_left_alone() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

final class Parcel {}

function unit(): string
{
    return defined('App\\Parcel::UNIT') ? Parcel::UN@here@IT : '';
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

/// A private one would be missing for every subclass, whose own constant `static::` reads.
#[test]
fn a_constant_the_called_class_answers_is_protected() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

class Parcel
{
    public function weigh(): string
    {
        return static::UN@here@IT;
    }
}
"#,
        expect![[r#"
            - Add constant UNIT to Parcel
                in src/Parcel.php:
                | {
                | ····protected const UNIT = '';
                |
                | ····public function weigh(): string
        "#]],
    );
}
