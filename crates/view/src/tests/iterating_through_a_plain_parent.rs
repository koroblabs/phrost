//! What a plain parent fixed about iterating holds for a generic child. Symfony's `InputBag<TInput>`
//! extends `ParameterBag`, named without arguments, which implements `IteratorAggregate<string,
//! mixed>` -- so a bag iterates as `mixed`, and its template is what `get()` returns. Taking the
//! last argument by convention made every cookie a `string`. A child whose iteration is its own
//! template still takes the argument.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_parent_fixed_element_beats_the_last_argument_and_a_tagged_template_still_takes_it() {
    check_view(
        r#"
//- /src/a.php
<?php
class Pen {}

/** @implements \IteratorAggregate<string, mixed> */
class Bag implements \IteratorAggregate
{
    /** @return \ArrayIterator<string, mixed> */
    public function getIterator(): \ArrayIterator { return new \ArrayIterator([]); }
}

/** @template T of string|int */
final class InBag extends Bag {}

/**
 * @template T
 * @implements \IteratorAggregate<int, T>
 */
class Items implements \IteratorAggregate
{
    /** @return \ArrayIterator<int, T> */
    public function getIterator(): \ArrayIterator { return new \ArrayIterator([]); }
}

class Uses
{
    /** @var InBag<string> */
    public InBag $cookies;

    /** @var Items<Pen> */
    public Items $pens;

    public function run(): void
    {
        foreach ($this->cookies as $cookie) {
            $coo@bag@kie;
        }
        foreach ($this->pens as $pen) {
            $pe@items@n;
        }
    }
}
"#,
        &[
            Query::variable_type("through a plain parent", "bag"),
            Query::variable_type("through its own template", "items"),
        ],
        expect![[r#"
            through a plain parent
            - mixed
            through its own template
            - Pen
        "#]],
    );
}
