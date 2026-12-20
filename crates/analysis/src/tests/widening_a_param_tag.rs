//! A `@param` narrower than what its callers pass, widened where only the tag refuses the value.

use expect_test::expect;

use super::{actions::check, actions_across_files};

fn check_across(fixture: &str, marker: &str, expect: expect_test::Expect) {
    actions_across_files::check_across(fixture, marker, "Let @param", expect);
}

#[test]
fn a_callee_in_another_file_has_its_tag_widened_there() {
    check_across(
        r#"
//- /src/Picker.php
<?php
namespace App;

final class Picker
{
    /**
     * @param array<string, string> $choices
     */
    public function pick(array $choices): string
    {
        return (string) reset($choices);
    }
}

//- /src/Page.php
<?php
namespace App;

final class Page
{
    public const STEPS = ['3' => 'Three', '9' => 'Nine'];

    public function render(Picker $picker): string
    {
        return $picker->pick(self::ST@here@EPS);
    }
}
"#,
        "here",
        expect![[r#"
            - Let @param $choices take array<int|string, string>
                in src/Picker.php:
                | ···· * @param array<int|string, string> $choices
                | ···· */
        "#]],
    );
}

#[test]
fn a_callee_in_a_dependency_is_left_alone() {
    const FIXTURE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src/"}}}

//- /vendor/acme/menus/src/Picker.php
<?php
namespace Acme\Menus;

final class Picker
{
    /**
     * @param array<string, string> $choices
     */
    public function pick(array $choices): string
    {
        return (string) reset($choices);
    }
}

//- /src/Page.php
<?php
namespace App;

use Acme\Menus\Picker;

final class Page
{
    public const STEPS = ['3' => 'Three', '9' => 'Nine'];

    public function render(Picker $picker): string
    {
        return $picker->pick(self::ST@here@EPS);
    }
}
"#;
    // The finding is there, so the empty menu below is the refusal and not a silence.
    super::diagnostics::check(
        FIXTURE.replace("@here@", "").as_str(),
        expect![[r#"
        12:30-12:41 error [incompatible-argument] $choices takes array<string, string>, and this is array<int, string>
    "#]],
    );
    check_across(
        FIXTURE,
        "here",
        expect![[r#"
            - (nothing on offer)
        "#]],
    );
}

#[test]
fn an_int_keyed_array_widens_the_key_of_a_string_keyed_tag() {
    check(
        r#"
//- /src/Menu.php
<?php
namespace App;

final class Menu
{
    public const SIZES = [
        'cup' => ['small' => 'Small', 'large' => 'Large'],
        'box' => ['6' => 'Six', '12' => 'Twelve'],
    ];

    /**
     * @param array<string, string> $choices
     *   The choices, by key.
     */
    private function labelFor(array $choices, string $key): string
    {
        return $choices[$key] ?? '';
    }

    public function show(string $kind, string $key): string
    {
        return $this->labelFor(self::SI@here@ZES[$kind] ?? [], $key);
    }
}
"#,
        "here",
        expect![[r#"
            - Let @param $choices take array<int|string, string>
                leaves `* @param array<int|string, string> $choices`
        "#]],
    );
}

#[test]
fn nothing_is_offered_where_the_hint_refuses_the_value_too() {
    check(
        r#"
//- /src/Clock.php
<?php
namespace App;

final class Tick {}

final class Clock
{
    /**
     * @param non-empty-string $label
     */
    private function stamp(string $label): string
    {
        return $label;
    }

    public function run(?Tick $tick): string
    {
        return $this->stamp(new T@here@ick());
    }
}
"#,
        "here",
        expect![[r#"
            - Extract $tick2
                leaves `return $this->stamp(new Tick());`
                leaves `return $this->stamp($tick2);`
        "#]],
    );
}

#[test]
fn an_untyped_parameter_widens_its_tag_by_a_union() {
    check(
        r#"
//- /src/Shelf.php
<?php
namespace App;

final class Label {}

final class Shelf
{
    /**
     * @param ?string $code
     */
    private function find($code): string
    {
        return (string) $code;
    }

    public function run(Label|string $code): string
    {
        return $this->find($c@here@ode);
    }
}
"#,
        "here",
        expect![[r#"
            - Extract $find
                leaves `return $this->find($code);`
                leaves `return $find;`
            - Let @param $code take string|\App\Label|null
                leaves `* @param string|\App\Label|null $code`
        "#]],
    );
}

#[test]
fn a_class_from_another_namespace_is_written_qualified_in_the_tag() {
    check_across(
        r#"
//- /src/Models/Order.php
<?php
namespace App\Models;

final class Order {}

//- /src/Billing/Invoice.php
<?php
namespace App\Billing;

final class Invoice {}

//- /src/Billing/Printer.php
<?php
namespace App\Billing;

final class Printer
{
    /**
     * @param Invoice $document
     */
    public function print($document): void
    {
    }
}

//- /src/Desk.php
<?php
namespace App;

use App\Billing\Printer;
use App\Models\Order;

final class Desk
{
    public function handle(Printer $printer, Order $order): void
    {
        $printer->print($or@here@der);
    }
}
"#,
        "here",
        expect![[r#"
            - Let @param $document take Invoice|\App\Models\Order
                in src/Billing/Printer.php:
                | ···· * @param Invoice|\App\Models\Order $document
                | ···· */
        "#]],
    );
}
