//! What a value binds a class's template to: its kind, unless the parameter that took it is
//! declared as a scalar -- PHPStan's rule, and the reason is the same on both sides. A `Box<1>`
//! built by `new Box(1)` would refuse the `2` its next `set()` is handed, while a parameter
//! written `string $value` beside `@template T of string` is an author asking for the literal.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_value_binds_its_kind_and_a_scalar_parameter_keeps_it() {
    // `new Box(1)` and `Box::wrap(1)` hold an `int`; `Label::of('draft')` holds the `'draft'` its
    // scalar parameter took, which is the control.
    check_asked_for(
        r#"
//- /src/Box.php
<?php
declare(strict_types=1);
namespace App;

/** @template T */
final class Box
{
    /** @param T $value */
    public function __construct(private mixed $value) {}

    /** @return T */
    public function get(): mixed
    {
        return $this->value;
    }

    /**
     * @template V
     * @param V $value
     * @return Box<V>
     */
    public static function wrap($value): self
    {
        return new self($value);
    }
}

/** @template T of string */
final class Label
{
    /** @param T $text */
    private function __construct(private string $text) {}

    /** @return T */
    public function text(): string
    {
        return $this->text;
    }

    /**
     * @template V of string
     * @param V $text
     * @return Label<V>
     */
    public static function of(string $text): self
    {
        return new self($text);
    }
}

final class Use_
{
    public function run(): bool
    {
        return (new Box(1))->get() === 2
            || Box::wrap(1)->get() === 2
            || Label::of('draft')->text() === 'sent';
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            57:16-57:53 warning [impossible-comparison] this is always false: the value is 'draft' here, and never 'sent'
        "#]],
    );
}
