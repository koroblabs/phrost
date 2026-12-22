//! `signature_change/added.rs`: a parameter added for an argument a call already passes.

use expect_test::{Expect, expect};
use phrost_model::PhpVersion;

use super::changing_a_signature::{changed_by, on_a_call, titles};

fn offered(fixture: &str, expect: Expect) {
    expect.assert_eq(&titles(fixture, on_a_call));
}

fn check(fixture: &str, title: &str, expect: Expect) {
    let php = Some(PhpVersion::PHP_8_0);
    expect.assert_eq(&changed_by(on_a_call, fixture, title, None, php));
}

/// What is offered for one argument more than `cut` takes, written as `argument`.
fn each_argument(arguments: &[&str], expect: Expect) {
    let out: String = arguments
        .iter()
        .map(|argument| {
            let fixture = format!(
                r#"
//- /src/Label.php
<?php
namespace App;
class Label {{ public function cut(string $text): string {{ return $text; }} }}
//- /src/Size.php
<?php
namespace App\\Print;
enum Size {{ case Small; const USUAL = 9; private const HIDDEN = 1; }}
//- /src/use.php
<?php
namespace App\\Http;
use App\\Label;
use App\\Print\\Size;
const LOCAL = 1;
class Page {{
    const WIDTH = 5;
    public ?Size $size = null;
    public function getWidth(): int {{ return 1; }}
    public function show(Label $l, Size $picked, $loose, ?string $maybe, int $text): void {{
        $l->@at@cut('a', {argument});
    }}
}}
"#
            )
            .replace("\\\\", "\\");
            format!("{argument}\n{}", titles(&fixture, on_a_call))
                .replace('\n', "\n  ")
                .trim_end()
                .to_owned()
                + "\n"
        })
        .collect();
    expect.assert_eq(&out);
}

#[test]
fn a_literal_is_a_default_or_a_value_for_every_call() {
    each_argument(
        &[
            "'en'",
            "5",
            "-1.5",
            "true",
            "[1, 'a' => [2]]",
            "60 * 60",
            "null",
        ],
        expect![[r#"
            'en'
              Add parameter string $arg2 = 'en' to cut()
              Add parameter string $arg2 to cut() and pass 'en' in every other call
            5
              Add parameter int $arg2 = 5 to cut()
              Add parameter int $arg2 to cut() and pass 5 in every other call
            -1.5
              Add parameter float $arg2 = -1.5 to cut()
              Add parameter float $arg2 to cut() and pass -1.5 in every other call
            true
              Add parameter bool $arg2 = true to cut()
              Add parameter bool $arg2 to cut() and pass true in every other call
            [1, 'a' => [2]]
              Add parameter array $arg2 = [1, 'a' => [2]] to cut()
              Add parameter array $arg2 to cut() and pass [1, 'a' => [2]] in every other call
            60 * 60
              Add parameter int $arg2 = 60 * 60 to cut()
              Add parameter int $arg2 to cut() and pass 60 * 60 in every other call
            null
              Add parameter $arg2 = null to cut()
              Add parameter $arg2 to cut() and pass null in every other call
        "#]],
    );
}

#[test]
fn a_constant_everybody_may_read_is_one_too() {
    each_argument(
        &["Size::Small", "Size::USUAL", "Size::class", "PHP_INT_MAX"],
        expect![[r#"
            Size::Small
              Add parameter Size $size = Size::Small to cut()
              Add parameter Size $size to cut() and pass Size::Small in every other call
            Size::USUAL
              Add parameter int $usual = Size::USUAL to cut()
              Add parameter int $usual to cut() and pass Size::USUAL in every other call
            Size::class
              Add parameter string $class = Size::class to cut()
              Add parameter string $class to cut() and pass Size::class in every other call
            PHP_INT_MAX
              Add parameter $arg2 = null to cut()
        "#]],
    );
}

#[test]
fn a_value_that_means_something_only_there_leaves_the_parameter_null() {
    each_argument(
        &[
            "$picked",
            "$loose",
            "$maybe",
            "$text",
            "$this->size",
            "$this->getWidth()",
            "new Size()",
            "self::WIDTH",
            "Size::HIDDEN",
            "LOCAL",
            "__CLASS__",
            "\"{$text}\"",
            "$this",
            "$_GET",
            "fn () => 1",
        ],
        expect![[r#"
            $picked
              Add parameter ?Size $picked = null to cut()
            $loose
              Add parameter $loose = null to cut()
            $maybe
              Add parameter ?string $maybe = null to cut()
            $text
              Add parameter ?int $text2 = null to cut()
            $this->size
              Add parameter ?Size $size = null to cut()
            $this->getWidth()
              Add parameter ?int $width = null to cut()
            new Size()
              Add parameter ?Size $size = null to cut()
            self::WIDTH
              Add parameter ?int $width = null to cut()
            Size::HIDDEN
              Add parameter ?int $hidden = null to cut()
            LOCAL
              Add parameter ?int $arg2 = null to cut()
            __CLASS__
              Add parameter ?string $arg2 = null to cut()
            "{$text}"
              Add parameter ?string $arg2 = null to cut()
            $this
              Add parameter ?Page $page = null to cut()
            $_GET
              Add parameter ?array $arg2 = null to cut()
            fn () => 1
              Add parameter $arg2 = null to cut()
        "#]],
    );
}

const STORES: &str = r#"
//- /src/Store.php
<?php
namespace App;
interface Store
{
    /**
     * Finds one.
     *
     * @param string $id The id.
     *
     * @return string
     */
    public function find(string $id): string;
}
//- /src/FileStore.php
<?php
namespace App\Files;

use App\Store;

class FileStore implements Store
{
    public function __construct(private Store $inner) {}

    public function find(
        string $id, // As it is in the path.
    ): string {
        return $this->inner->find($id) . array_map(fn ($one) => $this->find($one), [])[0];
    }
}
//- /src/Kept.php
<?php
namespace App\Files;
class Kept extends FileStore
{
    public function find(string $id): string { return parent::find($id); }
}
//- /src/Mode.php
<?php
namespace App\Reading;
enum Mode { case Fast; case Slow; }
//- /src/use.php
<?php
namespace App\Http;
use App\Reading\Mode;
use App\Store;
function first(Store $store): void { $store->@at@find('a', Mode::Fast); }
//- /src/others.php
<?php
namespace App\Other;
use App\Store;
function second(Store $store, $unknown): void {
    $store->find($store->find('a'));
    $store->find(
        'b',
    );
    $store->find(
        'c' // The last.
    );
    $store->find(id: 'd');
    $unknown->find('e');
}
"#;

#[test]
fn a_value_goes_into_every_call_and_is_handed_on_inside_the_method() {
    check(
        STORES,
        "Add parameter Mode $mode to find() and pass Mode::Fast in every other call",
        expect![[r#"
            //- src/Store.php
            <?php
            namespace App;
            use App\Reading\Mode;
            interface Store
            {
                /**
                 * Finds one.
                 *
                 * @param string $id The id.
                 * @param Mode $mode The mode.
                 *
                 * @return string
                 */
                public function find(string $id, Mode $mode): string;
            }
            //- src/FileStore.php
            <?php
            namespace App\Files;

            use App\Reading\Mode;
            use App\Store;

            class FileStore implements Store
            {
                public function __construct(private Store $inner) {}

                public function find(
                    string $id, // As it is in the path.
                    Mode $mode,
                ): string {
                    return $this->inner->find($id, $mode) . array_map(fn ($one) => $this->find($one, $mode), [])[0];
                }
            }
            //- src/Kept.php
            <?php
            namespace App\Files;
            use App\Reading\Mode;
            class Kept extends FileStore
            {
                public function find(string $id, Mode $mode): string { return parent::find($id, $mode); }
            }
            //- src/others.php
            <?php
            namespace App\Other;
            use App\Reading\Mode;
            use App\Store;
            function second(Store $store, $unknown): void {
                $store->find($store->find('a', Mode::Fast), Mode::Fast);
                $store->find(
                    'b',
                    Mode::Fast,
                );
                $store->find(
                    'c', // The last.
                    Mode::Fast
                );
                $store->find(id: 'd', mode: Mode::Fast);
                $unknown->find('e');
            }
            note: 1 call to `find()` on a value whose class is not known was left as written.
        "#]],
    );
}

#[test]
fn a_default_leaves_the_calls_alone_but_for_the_ones_inside_the_method() {
    check(
        STORES,
        "Add parameter Mode $mode = Mode::Fast to find()",
        expect![[r#"
            //- src/Store.php
            <?php
            namespace App;
            use App\Reading\Mode;
            interface Store
            {
                /**
                 * Finds one.
                 *
                 * @param string $id The id.
                 * @param Mode $mode The mode.
                 *
                 * @return string
                 */
                public function find(string $id, Mode $mode = Mode::Fast): string;
            }
            //- src/FileStore.php
            <?php
            namespace App\Files;

            use App\Reading\Mode;
            use App\Store;

            class FileStore implements Store
            {
                public function __construct(private Store $inner) {}

                public function find(
                    string $id, // As it is in the path.
                    Mode $mode = Mode::Fast,
                ): string {
                    return $this->inner->find($id, $mode) . array_map(fn ($one) => $this->find($one, $mode), [])[0];
                }
            }
            //- src/Kept.php
            <?php
            namespace App\Files;
            use App\Reading\Mode;
            class Kept extends FileStore
            {
                public function find(string $id, Mode $mode = Mode::Fast): string { return parent::find($id, $mode); }
            }
        "#]],
    );
}

#[test]
fn a_function_and_a_constructor_without_parentheses_take_one() {
    check(
        r#"
//- /src/a.php
<?php
function stamp() { return 1; }
stamp();
stamp(@at@5);
"#,
        "Add parameter int $arg1 to stamp() and pass 5 in every other call",
        expect![[r#"
            //- src/a.php
            <?php
            function stamp(int $arg1) { return 1; }
            stamp(5);
            stamp(5);
        "#]],
    );
    check(
        r#"
//- /src/a.php
<?php
class Bell { public function __construct() {} }
class Loud extends Bell {}
$a = new Bell;
$b = new Loud();
$c = new Bell(@at@true);
"#,
        "Add parameter bool $arg1 to Bell::__construct() and pass true in every other call",
        expect![[r#"
            //- src/a.php
            <?php
            class Bell { public function __construct(bool $arg1) {} }
            class Loud extends Bell {}
            $a = new Bell(true);
            $b = new Loud(true);
            $c = new Bell(true);
        "#]],
    );
}

#[test]
fn the_first_parameter_is_documented_where_the_result_is() {
    check(
        r#"
//- /src/a.php
<?php
class Tree {
    /**
     * Says how deep it is.
     *
     * @return int
     */
    public function depth(): int { return 1; }
}
function f(Tree $tree, Tree $other): void { $tree->depth(@at@$other); }
"#,
        "Add parameter ?Tree $other = null to depth()",
        expect![[r#"
            //- src/a.php
            <?php
            class Tree {
                /**
                 * Says how deep it is.
                 *
                 * @param Tree|null $other The other.
                 * @return int
                 */
                public function depth(?Tree $other = null): int { return 1; }
            }
            function f(Tree $tree, Tree $other): void { $tree->depth($other); }
        "#]],
    );
}

#[test]
fn an_optional_argument_left_out_is_stepped_over_by_name() {
    check(
        r#"
//- /src/a.php
<?php
class Tree {
    public function walk(string $node, int $depth = 0): void {
        $this->walk($node);
    }
}
function f(Tree $tree, bool $deep): void {
    $tree->walk('a');
    $tree->walk('a', 1, @at@$deep);
}
"#,
        "Add parameter ?bool $deep = null to walk()",
        expect![[r#"
            //- src/a.php
            <?php
            class Tree {
                public function walk(string $node, int $depth = 0, ?bool $deep = null): void {
                    $this->walk($node, deep: $deep);
                }
            }
            function f(Tree $tree, bool $deep): void {
                $tree->walk('a');
                $tree->walk('a', 1, $deep);
            }
        "#]],
    );
}

#[test]
fn a_required_one_is_not_offered_after_an_optional_one() {
    offered(
        r#"
//- /src/a.php
<?php
function cut(string $text, int $size = 9): void {}
cut('a', 1, @at@true);
"#,
        expect![[r#"
            Add parameter bool $arg3 = true to cut()
        "#]],
    );
}

#[test]
fn what_is_not_ours_to_change_offers_nothing() {
    offered(
        r#"
//- /vendor/a/Store.php
<?php
interface Store { public function find(string $id): string; }
//- /src/a.php
<?php
class Mine implements Store { public function find(string $id): string { return $id; } }
function f(Mine $mine): void { $mine->find('a', @at@true); }
"#,
        expect![[""]],
    );
}

#[test]
fn a_name_the_body_already_uses_is_refused() {
    check(
        r#"
//- /src/a.php
<?php
class Tree { public function walk(string $node): void { $deep = 1; echo $deep; } }
function f(Tree $tree, bool $deep): void { $tree->walk('a', @at@$deep); }
"#,
        "Add parameter ?bool $deep = null to walk()",
        expect![[r#"
            refused: `$deep` is already used here.
            src/a.php: $deep
        "#]],
    );
}

#[test]
fn a_call_in_a_closure_cannot_hand_it_on() {
    check(
        r#"
//- /src/a.php
<?php
class Tree {
    public function walk(string $node): void {
        array_map(function ($child) { $this->walk($child); }, []);
    }
}
function f(Tree $tree, bool $deep): void { $tree->walk('a', @at@$deep); }
"#,
        "Add parameter ?bool $deep = null to walk()",
        expect![[r#"
            refused: This call has to pass `$deep` on, and the closure it is in does not see it.
            src/a.php: walk
        "#]],
    );
}

const HANDED: &str = r#"
//- /src/a.php
<?php
class Tree {
    public function walk(string $node): void {}
}
function f(Tree $tree, array $all): void {
    array_map($tree->walk(...), $all);
    $tree->walk('a', @at@true);
}
"#;

#[test]
fn a_callable_is_noted_for_an_optional_one_and_refuses_a_required_one() {
    check(
        HANDED,
        "Add parameter bool $arg2 = true to walk()",
        expect![[r#"
            //- src/a.php
            <?php
            class Tree {
                public function walk(string $node, bool $arg2 = true): void {}
            }
            function f(Tree $tree, array $all): void {
                array_map($tree->walk(...), $all);
                $tree->walk('a', true);
            }
            note: `walk()` is handed over as a callable in 1 place: check that nothing calls it with more than it used to take.
        "#]],
    );
    check(
        HANDED,
        "Add parameter bool $arg2 to walk() and pass true in every other call",
        expect![[r#"
            refused: `walk()` is handed over here rather than called, and what calls it then cannot be seen.
            src/a.php: walk
        "#]],
    );
}

#[test]
fn a_spread_refuses_a_value_and_not_a_default() {
    let fixture = r#"
//- /src/a.php
<?php
class Tree {
    public function walk(string $node): void {}
}
function f(Tree $tree, array $all): void {
    $tree->walk(...$all);
    $tree->walk('a', @at@true);
}
"#;
    check(
        fixture,
        "Add parameter bool $arg2 = true to walk()",
        expect![[r#"
            //- src/a.php
            <?php
            class Tree {
                public function walk(string $node, bool $arg2 = true): void {}
            }
            function f(Tree $tree, array $all): void {
                $tree->walk(...$all);
                $tree->walk('a', true);
            }
        "#]],
    );
    check(
        fixture,
        "Add parameter bool $arg2 to walk() and pass true in every other call",
        expect![[r#"
            refused: This call spreads an array, which may already hold what the new parameter takes.
            src/a.php: ...$all
        "#]],
    );
}

#[test]
fn a_service_the_container_builds_takes_only_an_optional_one() {
    let fixture = r#"
//- /src/Till.php
<?php
namespace App;
class Till { public function __construct(string $name) {} }
new Till('a', @at@true);
"#;
    let services = "services:\n  till:\n    class: App\\Till\n    arguments: ['a']\n";
    let on = |title: &str| {
        let php = Some(PhpVersion::PHP_8_0);
        changed_by(on_a_call, fixture, title, Some(services), php)
    };
    expect![[r#"
        //- src/Till.php
        <?php
        namespace App;
        class Till { public function __construct(string $name, bool $arg2 = true) {} }
        new Till('a', true);
    "#]]
    .assert_eq(&on(
        "Add parameter bool $arg2 = true to Till::__construct()",
    ));
    expect![[r#"
        refused: This service is built by the container, which has no value for the new parameter. An optional one would do.
        /app.services.yml
    "#]].assert_eq(&on(
        "Add parameter bool $arg2 to Till::__construct() and pass true in every other call",
    ));
}
