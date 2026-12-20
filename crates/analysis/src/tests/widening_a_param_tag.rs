//! A `@param` narrower than what its callers pass, widened where only the tag refuses the value.

use expect_test::expect;

use super::actions::check;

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
            - Let @param $code take string|Label|null
                leaves `* @param string|Label|null $code`
        "#]],
    );
}
