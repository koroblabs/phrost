//! The method a call reaches for, added to the project's own class that does not declare it.

use expect_test::{Expect, expect};

use super::actions_across_files;

fn check(fixture: &str, expect: Expect) {
    actions_across_files::check_across(fixture, "here", "Add method", expect);
}

#[test]
fn a_call_on_a_class_in_another_file_adds_the_method_there() {
    check(
        r#"
//- /src/Library/Shelf.php
<?php
namespace App\Library;

final class Shelf
{
    private array $books = [];

    public function count(): int
    {
        return count($this->books);
    }
}

//- /src/Book.php
<?php
namespace App;

final class Book {}

//- /src/Librarian.php
<?php
namespace App;

use App\Library\Shelf;

final class Librarian
{
    private $catalogue;

    public function file(Shelf $shelf, Book $book, ?string $note): void
    {
        $shelf->pla@here@ce($book, 3, $note, $this->catalogue);
    }
}
"#,
        expect![[r#"
            - Add method place() to Shelf
                in src/Library/Shelf.php:
                | ····}
                |
                | ····public function place(\App\Book $book, int $arg2, ?string $note, $catalogue)
                | ····{
                | ····}
                | }
        "#]],
    );
}

#[test]
fn a_call_on_the_class_itself_adds_a_private_method_in_the_same_file() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    public function close(array $entries): void
    {
        foreach ($entries as $entry) {
            $this->po@here@st($entry, true);
        }
    }
}
"#,
        expect![[r#"
            - Add method post() to Ledger
                in src/Ledger.php:
                | ····}
                |
                | ····private function post($entry, bool $arg2)
                | ····{
                | ····}
                | }
        "#]],
    );
}

#[test]
fn a_static_call_from_a_static_method_adds_a_static_one_to_an_empty_body() {
    check(
        r#"
//- /src/Slug.php
<?php
namespace App;

final class Slug {}

//- /src/Titles.php
<?php
namespace App;

final class Titles
{
    public static function of(string $title): string
    {
        return Slug::fr@here@om($title);
    }
}
"#,
        expect![[r#"
            - Add method from() to Slug
                in src/Slug.php:
                | final class Slug {
                | ····public static function from(string $title)
                | ····{
                | ····}
                | }
        "#]],
    );
}

#[test]
fn an_interface_is_left_alone() {
    check(
        r#"
//- /src/Clock.php
<?php
namespace App;

interface Clock
{
    public function now(): \DateTimeImmutable;
}

//- /src/Stamp.php
<?php
namespace App;

final class Stamp
{
    public function of(Clock $clock): string
    {
        return $clock->to@here@day();
    }
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn a_class_in_a_dependency_is_left_alone() {
    check(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}

//- /vendor/acme/mail/src/Mailer.php
<?php
namespace Acme\Mail;

final class Mailer
{
    public function send(string $to): void {}
}

//- /src/Welcome.php
<?php
namespace App;

use Acme\Mail\Mailer;

final class Welcome
{
    public function greet(Mailer $mailer): void
    {
        $mailer->que@here@ue('someone');
    }
}
"#,
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn a_superglobal_argument_does_not_name_the_parameter() {
    check(
        r#"
//- /src/Intake.php
<?php
namespace App;

final class Intake
{
    public function take(): void
    {
        $this->rec@here@ord($_POST);
    }
}
"#,
        expect![[r#"
            - Add method record() to Intake
                in src/Intake.php:
                | ····}
                |
                | ····private function record(array $arg1)
                | ····{
                | ····}
                | }
        "#]],
    );
}

#[test]
fn a_self_call_inside_a_static_closure_adds_a_static_method() {
    check(
        r#"
//- /src/Totals.php
<?php
namespace App;

final class Totals
{
    public function all(array $rows): array
    {
        return array_map(static fn ($row) => self::ro@here@und($row), $rows);
    }
}
"#,
        expect![[r#"
            - Add method round() to Totals
                in src/Totals.php:
                | ····}
                |
                | ····private static function round($row)
                | ····{
                | ····}
                | }
        "#]],
    );
}

#[test]
fn a_class_the_target_file_imports_under_the_same_name_roots_the_hint() {
    check(
        r#"
//- /src/Invoice.php
<?php
namespace App;

final class Invoice {}

//- /src/Archive/Invoice.php
<?php
namespace App\Archive;

final class Invoice {}

//- /src/Mailer.php
<?php
namespace App;

use App\Archive\Invoice as Invoice;

final class Mailer
{
    public function send(): void
    {
    }
}

//- /src/Billing.php
<?php
namespace App;

final class Billing
{
    public function run(Mailer $mailer, Invoice $invoice): void
    {
        $mailer->at@here@tach($invoice);
    }
}
"#,
        expect![[r#"
            - Add method attach() to Mailer
                in src/Mailer.php:
                | ····}
                |
                | ····public function attach(\App\Invoice $invoice)
                | ····{
                | ····}
                | }
        "#]],
    );
}
