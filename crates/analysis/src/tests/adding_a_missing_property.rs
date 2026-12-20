//! The property an access reaches for, declared in the project's own class that lacks it.

use expect_test::{Expect, expect};

use super::actions_across_files;

fn check(fixture: &str, expect: Expect) {
    actions_across_files::check_across(fixture, "here", "Add property", expect);
}

#[test]
fn a_write_in_the_constructor_declares_the_type_it_was_given() {
    check(
        r#"
//- /src/Clock.php
<?php
namespace App;

final class Clock {}

//- /src/Report.php
<?php
namespace App;

final class Report
{
    private string $title = '';

    public function __construct(Clock $clock)
    {
        $this->cl@here@ock = $clock;
    }
}
"#,
        expect![[r#"
            - Add property $clock to Report
                in src/Report.php:
                | ····private string $title = '';
                | ····private Clock $clock;
        "#]],
    );
}

#[test]
fn a_write_elsewhere_declares_it_nullable_until_then() {
    check(
        r#"
//- /src/Basket.php
<?php
namespace App;

final class Basket
{
    public function total(): int
    {
        return 0;
    }

    public function close(int $at): void
    {
        $this->clo@here@sedAt = $at;
    }
}
"#,
        expect![[r#"
            - Add property $closedAt to Basket
                in src/Basket.php:
                | {
                | ····private ?int $closedAt = null;
                |
                | ····public function total(): int
        "#]],
    );
}

#[test]
fn a_read_on_a_class_in_another_file_declares_it_untyped_and_public() {
    check(
        r#"
//- /src/Parcel.php
<?php
namespace App;

final class Parcel
{
}

//- /src/Courier.php
<?php
namespace App;

final class Courier
{
    public function weigh(Parcel $parcel): mixed
    {
        return $parcel->wei@here@ght;
    }
}
"#,
        expect![[r#"
            - Add property $weight to Parcel
                in src/Parcel.php:
                | {
                | ····public $weight;
                | }
        "#]],
    );
}

#[test]
fn a_promoted_parameter_is_not_where_the_new_one_goes() {
    check(
        r#"
//- /src/Badge.php
<?php
namespace App;

final class Badge
{
    public function __construct(private string $label) {}

    public function shout(): string
    {
        $this->sho@here@uted = true;
        return strtoupper($this->label);
    }
}
"#,
        expect![[r#"
            - Add property $shouted to Badge
                in src/Badge.php:
                | {
                | ····private ?bool $shouted = null;
                |
                | ····public function __construct(private string $label) {}
        "#]],
    );
}

#[test]
fn a_read_beside_a_write_in_the_class_takes_the_written_type() {
    check(
        r#"
//- /src/Meter.php
<?php
namespace App;

final class Meter
{
    public function __construct(float $start)
    {
        $this->reading = $start;
    }

    public function show(): string
    {
        return (string) $this->read@here@ing;
    }
}
"#,
        expect![[r#"
            - Add property $reading to Meter
                in src/Meter.php:
                | {
                | ····private float $reading;
                |
                | ····public function __construct(float $start)
        "#]],
    );
}
