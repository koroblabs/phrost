//! `method_inlining`: a method's code where every call to it stood, and the method gone.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_model::{FileId, TextRange};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use super::changing_a_signature::carried_out;
use crate::{InlinePlan, method_inlining};

/// The project after the method at `@at@` is inlined, or why it is not.
pub(super) fn inlined(fixture: &str) -> String {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let at = spec.markers().position("at");
    let file = world.file_id(&at.path);
    let paths: Vec<&str> = spec.files().iter().map(|file| file.path()).collect();
    let is_own = |file: FileId| !world.path_of(file).starts_with("vendor/");
    let chosen = std::cell::RefCell::new(None);
    with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        *chosen.borrow_mut() = method_inlining(&view, TextRange::empty(at.offset), &is_own);
        String::new()
    });
    spec.markers().assert_all_used();
    let Some((_, asked)) = chosen.into_inner() else {
        return "(nothing offered)\n".to_owned();
    };
    carried_out(&world, &paths, file, None, |view| {
        InlinePlan::new(view, asked.clone(), &is_own)
    })
}

pub(super) fn check(fixture: &str, expect: Expect) {
    expect.assert_eq(&inlined(fixture));
}

/// Members of one class, the method to inline named at `@at@`.
fn in_a_class(members: &str) -> String {
    let fixture = format!("\n//- /src/Order.php\n<?php\nclass Order\n{{\n{members}\n}}\n");
    let out = inlined(&fixture);
    let body = out
        .strip_prefix("//- src/Order.php\n<?php\nclass Order\n{\n")
        .unwrap_or(&out);
    let (body, notes) = body.split_once("\n}\n").unwrap_or((body, ""));
    format!("{}\n{notes}", body.trim_end())
}

fn check_class(members: &str, expect: Expect) {
    // From the first column: a snapshot that begins with padding is indented again by `cargo fmt`.
    let out = in_a_class(members);
    let out: Vec<&str> = out
        .split('\n')
        .map(|line| line.strip_prefix("    ").unwrap_or(line))
        .collect();
    expect.assert_eq(&out.join("\n"));
}

/// `$given` passed to a method whose body is `return` and the expression, the call where `CALL` is.
fn returning(expression: &str, given: &str, around: &str) -> String {
    let call = around.replace("CALL", &format!("$this->of({given})"));
    let out = in_a_class(&format!(
        "    public int $n = 1;\n\n    private function @at@of($x) {{ return {expression}; }}\n\n    public function run(Order $o, int $a, int $b)\n    {{\n        {call}\n    }}"
    ));
    out.lines()
        .find(|line| line.starts_with("        "))
        .or_else(|| out.lines().next())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[test]
fn a_returned_value_stands_where_each_call_did() {
    check(
        r#"
//- /src/Order.php
<?php
namespace App;

class Order
{
    private array $lines = [];

    /**
     * What it comes to.
     */
    public function @at@total(int $tax): int
    {
        return array_sum($this->lines) + $tax;
    }

    public function isFree(): bool
    {
        return $this->total(0) === 0;
    }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            class Order
            {
                private array $lines = [];

                public function isFree(): bool
                {
                    return (array_sum($this->lines) + 0) === 0;
                }
            }
            note: `total()` is declared to return `int` and converted its value to one; written in place, nothing does.
        "#]],
    );
}

#[test]
fn a_class_is_named_as_the_calling_file_names_it() {
    check(
        r#"
//- /src/Tax/Rate.php
<?php
namespace App\Tax;

class Rate { public const HIGH = 2; public static function of(int $n): self { return new self(); } }
//- /src/Order.php
<?php
namespace App;

use App\Tax\Rate;

class Order
{
    public const LIMIT = 3;
    public int $n = 0;
    public function @at@rate(): Rate
    {
        return Rate::of($this->n * self::LIMIT);
    }
}
//- /src/Till/Till.php
<?php
namespace App\Till;

use App\Order;

class Till
{
    public function ring(Order $order)
    {
        return $order->rate();
    }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            use App\Tax\Rate;

            class Order
            {
                public const LIMIT = 3;
                public int $n = 0;
            }
            //- src/Till/Till.php
            <?php
            namespace App\Till;

            use App\Order;
            use App\Tax\Rate;

            class Till
            {
                public function ring(Order $order)
                {
                    return Rate::of($order->n * Order::LIMIT);
                }
            }
        "#]],
    );
}

#[test]
fn brackets_are_written_where_the_value_binds_looser_than_the_call_did() {
    let of = |around: &str| returning("$x + 1", "$a", around);
    let mut out = String::new();
    for around in [
        "return CALL;",
        "return CALL * 2;",
        "return f(CALL, 1);",
        "return $a && CALL;",
        "return $a ? CALL : 0;",
        "return !CALL;",
        "$r = CALL;",
        "$r .= CALL;",
        "return [CALL => CALL];",
        "return \"{$this->n}\" . CALL;",
    ] {
        out.push_str(&format!("{around} => {}\n", of(around)));
    }
    out.push_str(&format!(
        "{}\n",
        returning("$x ? 1 : 2", "$a", "return $b && CALL;")
    ));
    out.push_str(&format!(
        "{}\n",
        returning("new Order()", "$a", "return CALL->n;")
    ));
    out.push_str(&format!(
        "{}\n",
        returning("$this->n", "$a", "return CALL();")
    ));
    out.push_str(&format!(
        "{}\n",
        returning("$this->n", "$a", "return \"is {CALL}\";")
    ));
    out.push_str(&format!(
        "{}\n",
        returning("$x + 1", "$a", "return \"is {CALL}\";")
    ));
    expect![[r#"
        return CALL; => return $a + 1;
        return CALL * 2; => return ($a + 1) * 2;
        return f(CALL, 1); => return f($a + 1, 1);
        return $a && CALL; => return $a && $a + 1;
        return $a ? CALL : 0; => return $a ? $a + 1 : 0;
        return !CALL; => return !($a + 1);
        $r = CALL; => $r = $a + 1;
        $r .= CALL; => $r .= $a + 1;
        return [CALL => CALL]; => return [($a + 1) => $a + 1];
        return "{$this->n}" . CALL; => return "{$this->n}" . ($a + 1);
        return $b && ($a ? 1 : 2);
        return (new Order())->n;
        return ($this->n)();
        return "is {$this->n}";
        refused: Only a variable can stand where this call does.
    "#]]
    .assert_eq(&out);
}

#[test]
fn an_argument_goes_in_only_where_nobody_could_tell() {
    let mut out = String::new();
    for (expression, given) in [
        ("$x * 2", "$a + $b"),
        ("$x * $x", "$a + $b"),
        ("f($x)", "$a + $b"),
        ("$x - 1", "-1"),
        ("'n'.$x.'m'", "2"),
        ("$x['id']", "[1, 2]"),
        ("$x instanceof Order", "$o->n"),
        ("$x instanceof Order", "[1]"),
        ("isset($x)", "$a"),
        ("isset($x)", "$o->next()"),
        ("isset($x->n)", "$o->next()"),
        ("$x ? 1 : 2", "$a and $b"),
        ("$x->n", "$o"),
        ("$x->n", "new Order()"),
        ("$x->n", "$this->next()"),
        ("$x + $x", "$this->next()"),
        ("$this->n + $x", "$this->next()"),
        ("$this->next() + $x", "$this->next()"),
        ("$this->next() + $x", "$this->n"),
        ("$this->n ?: $x", "$this->next()"),
        ("1", "$this->next()"),
        ("1", "$this->n"),
        ("$x", "$a = 2"),
        ("\"is $x\"", "$b"),
        ("\"is $x\"", "2"),
        ("$this->$x", "'n'"),
        ("fn ($y) => $x + $y", "$a"),
        ("fn ($a) => $x + $a", "$a"),
        ("function () use ($x) { return $x; }", "$a"),
        ("function () use ($x) { return $x; }", "3"),
    ] {
        out.push_str(&format!(
            "return {expression}; of({given}) => {}\n",
            returning(expression, given, "return 1 + CALL;")
        ));
    }
    expect![[r#"
        return $x * 2; of($a + $b) => return 1 + (($a + $b) * 2);
        return $x * $x; of($a + $b) => return 1 + (($a + $b) * ($a + $b));
        return f($x); of($a + $b) => return 1 + f($a + $b);
        return $x - 1; of(-1) => return 1 + ((-1) - 1);
        return 'n'.$x.'m'; of(2) => return 1 + ('n'.(2).'m');
        return $x['id']; of([1, 2]) => return 1 + ([1, 2])['id'];
        return $x instanceof Order; of($o->n) => return 1 + ($o->n instanceof Order);
        return $x instanceof Order; of([1]) => refused: Its body reads a variable where nothing but a variable can stand.
        return isset($x); of($a) => return 1 + (isset($a));
        return isset($x); of($o->next()) => refused: Its body reads a variable where nothing but a variable can stand.
        return isset($x->n); of($o->next()) => return 1 + (isset($o->next()->n));
        return $x ? 1 : 2; of($a and $b) => return 1 + (($a and $b) ? 1 : 2);
        return $x->n; of($o) => return 1 + $o->n;
        return $x->n; of(new Order()) => return 1 + (new Order())->n;
        return $x->n; of($this->next()) => return 1 + $this->next()->n;
        return $x + $x; of($this->next()) => refused: The value for `$x` calls something, and would do it more than once.
        return $this->n + $x; of($this->next()) => return 1 + ($this->n + $this->next());
        return $this->next() + $x; of($this->next()) => refused: The value for `$x` calls something, and would do it after something else, or not at all.
        return $this->next() + $x; of($this->n) => refused: The value for `$x` would be read after something that may change it.
        return $this->n ?: $x; of($this->next()) => refused: The value for `$x` calls something, and would do it after something else, or not at all.
        return 1; of($this->next()) => refused: The value for `$x` calls something, and nothing in the body reads it.
        return 1; of($this->n) => return 1 + 1;
        return $x; of($a = 2) => refused: The value for `$x` writes a variable on the way.
        return "is $x"; of($b) => return 1 + ("is $b");
        return "is $x"; of(2) => refused: Its body reads a variable where nothing but a variable can stand.
        return $this->$x; of('n') => refused: Its body reads a variable where nothing but a variable can stand.
        return fn ($y) => $x + $y; of($a) => return 1 + (fn ($y) => $a + $y);
        return fn ($a) => $x + $a; of($a) => refused: A closure in its body has a variable of the same name.
        return function () use ($x) { return $x; }; of($a) => return 1 + (function () use ($a) { return $a; });
        return function () use ($x) { return $x; }; of(3) => refused: Its body reads a variable where nothing but a variable can stand.
    "#]].assert_eq(&out);
}

#[test]
fn several_statements_stand_where_the_statement_did() {
    check_class(
        r#"    private array $lines = [];

    /** Adds a line. */
    private function @at@add(string $name, int $count): void
    {
        // A line of nothing is no line.
        if ($count > 0) {
            $this->lines[$name] = $count;
        }
    }

    public function fill(array $rows): void
    {
        foreach ($rows as $row) {
            $this->add($row['name'], $row['count']);
        }
        $this->add('free', 1);
    }"#,
        expect![[r#"
                private array $lines = [];

                public function fill(array $rows): void
                {
                    foreach ($rows as $row) {
                        $name = $row['name'];
                        $count = $row['count'];
                        // A line of nothing is no line.
                        if ($count > 0) {
                            $this->lines[$name] = $count;
                        }
                    }
                    // A line of nothing is no line.
                    if (1 > 0) {
                        $this->lines['free'] = 1;
                    }
                }
        "#]],
    );
}

#[test]
fn a_result_is_kept_in_what_the_call_was_assigned_to() {
    check_class(
        r#"    private function @at@sum(array $rows): int
    {
        $total = 0;
        foreach ($rows as $row) {
            $total += $row;
        }

        return $total;
    }

    public function one(array $all): int
    {
        $sum = $this->sum($all);

        return $sum;
    }

    public function two(array $total, array $row): int
    {
        return $this->sum($total);
    }

    public function three(array $rows): void
    {
        try {
            $sum = $this->sum($rows);
        } finally {
            echo $sum;
        }
        $this->last = $this->sum($rows);
        $this->sum($rows);
    }"#,
        expect![[r#"
            public function one(array $all): int
            {
                $sum = 0;
                foreach ($all as $row) {
                    $sum += $row;
                }

                return $sum;
            }

            public function two(array $total, array $row): int
            {
                $total2 = 0;
                foreach ($total as $row2) {
                    $total2 += $row2;
                }

                return $total2;
            }

            public function three(array $rows): void
            {
                try {
                    $total = 0;
                    foreach ($rows as $row) {
                        $total += $row;
                    }

                    $sum = $total;
                } finally {
                    echo $sum;
                }
                $total = 0;
                foreach ($rows as $row) {
                    $total += $row;
                }

                $this->last = $total;
                $total = 0;
                foreach ($rows as $row) {
                    $total += $row;
                }
            }
            note: `sum()` is declared to return `int` and converted its value to one; written in place, nothing does.
        "#]],
    );
}

#[test]
fn a_parameter_the_body_writes_gets_a_variable() {
    check_class(
        r#"    private function @at@cut(string $text, int $size = 9): string
    {
        $text = trim($text);

        return substr($text, 0, $size);
    }

    public function one(string $name, string $text): string
    {
        $label = $this->cut($name);
        $text = $this->cut($text, size: 3);

        return $label . $text;
    }"#,
        expect![[r#"
            public function one(string $name, string $text): string
            {
                $text2 = $name;
                $text2 = trim($text2);

                $label = substr($text2, 0, 9);
                $text2 = $text;
                $text2 = trim($text2);

                $text = substr($text2, 0, 3);

                return $label . $text;
            }
            note: `cut()` is declared to return `string` and converted its value to one; written in place, nothing does.
        "#]],
    );
}

#[test]
fn a_result_that_is_the_parameter_needs_no_variable() {
    check_class(
        r#"    private function @at@clean(string $text): string
    {
        $text = trim($text);
        $text = strtolower($text);

        return $text;
    }

    public function one(string $name, string $title): string
    {
        $name = $this->clean($name);
        $short = $this->clean($title);

        return $name . $short;
    }"#,
        expect![[r#"
            public function one(string $name, string $title): string
            {
                $name = trim($name);
                $name = strtolower($name);
                $short = $title;
                $short = trim($short);
                $short = strtolower($short);

                return $name . $short;
            }
            note: `clean()` is declared to return `string` and converted its value to one; written in place, nothing does.
        "#]],
    );
}

#[test]
fn a_body_that_returns_from_several_places_takes_a_returned_call() {
    let body = r#"    private function @at@sign(int $n): string
    {
        if ($n < 0) {
            return 'minus';
        }

        return 'plus';
    }

"#;
    check_class(
        &format!(
            "{body}    public function one(int $m): string\n    {{\n        return $this->sign($m);\n    }}"
        ),
        expect![[r#"
                public function one(int $m): string
                {
                    if ($m < 0) {
                        return 'minus';
                    }

                    return 'plus';
                }
        "#]],
    );
    check_class(
        &format!(
            "{body}    public function one(int $m): string\n    {{\n        $s = $this->sign($m);\n        return $s;\n    }}"
        ),
        expect![[r#"
            refused: It returns from several places, which only a call that is itself returned can hold.
            src/Order.php: sign
        "#]],
    );
}

#[test]
fn a_statement_with_room_for_one_takes_one() {
    check_class(
        r#"    private function @at@note(string $what): void
    {
        echo $what;
    }

    public function one(bool $loud): void
    {
        if ($loud) $this->note('one');
    }"#,
        expect![[r#"
                public function one(bool $loud): void
                {
                    if ($loud) echo 'one';
                }
        "#]],
    );
    check_class(
        r#"    private function @at@note(string $what): void
    {
        echo $what;
        echo "\n";
    }

    public function one(bool $loud): void
    {
        if ($loud) $this->note('one');
    }"#,
        expect![[r#"
            refused: Several statements would stand here, and there is only room for one.
            src/Order.php: note
        "#]],
    );
}

#[test]
fn a_call_inside_an_argument_goes_with_it() {
    check_class(
        r#"    private function @at@next(int $n): int
    {
        return $n + 1;
    }

    public function one(int $m): int
    {
        return $this->next($this->next($m)) * $this->next(2);
    }"#,
        expect![[r#"
                public function one(int $m): int
                {
                    return (($m + 1) + 1) * (2 + 1);
                }
        "#]],
    );
}

#[test]
fn a_function_goes_with_the_lines_that_import_it() {
    check(
        r#"
//- /src/text.php
<?php
namespace App\Text;

const LIMIT = 4;

function shout(string $text): string { return $text . '!'; }

function @at@cut(string $text): string
{
    return shout(substr($text, 0, LIMIT));
}
//- /src/use.php
<?php
namespace App;

use function App\Text\cut;
use function App\Text\shout;

/** @see cut() */
echo cut('one'), shout('two');
"#,
        expect![[r#"
            //- src/text.php
            <?php
            namespace App\Text;

            const LIMIT = 4;

            function shout(string $text): string { return $text . '!'; }
            //- src/use.php
            <?php
            namespace App;

            use function App\Text\shout;

            /** @see cut() */
            echo shout(substr('one', 0, \App\Text\LIMIT)), shout('two');
            note: 1 comment still names `cut()`.
        "#]],
    );
}

#[test]
fn a_receiver_that_is_no_variable_gets_one_where_there_is_room() {
    check(
        r#"
//- /src/Cart.php
<?php
class Cart
{
    public int $n = 0;
    public array $log = [];
    public function @at@grow(int $by): void
    {
        $this->n += $by;
        $this->log[] = $by;
    }
}
//- /src/Shop.php
<?php
class Shop
{
    public Cart $cart;
    public function cart(): Cart { return $this->cart; }
    public function one(Cart $other): void
    {
        $other->grow(1);
        $this->cart->grow(2);
        $this->cart()->grow($other->n);
    }
}
"#,
        expect![[r#"
            //- src/Cart.php
            <?php
            class Cart
            {
                public int $n = 0;
                public array $log = [];
            }
            //- src/Shop.php
            <?php
            class Shop
            {
                public Cart $cart;
                public function cart(): Cart { return $this->cart; }
                public function one(Cart $other): void
                {
                    $other->n += 1;
                    $other->log[] = 1;
                    $cart = $this->cart;
                    $cart->n += 2;
                    $cart->log[] = 2;
                    $cart = $this->cart();
                    $by = $other->n;
                    $cart->n += $by;
                    $cart->log[] = $by;
                }
            }
        "#]],
    );
}

#[test]
fn a_chain_keeps_the_lines_it_is_written_on() {
    check_class(
        r#"    public function @at@named(string $name): static
    {
        return $this->with([
            'name' => $name,
        ]);
    }

    public function one(Order $other)
    {
        return $other
            ->named('one')
            ->with([]);
    }"#,
        expect![[r#"
                public function one(Order $other)
                {
                    return $other
                        ->with([
                            'name' => 'one',
                        ])
                        ->with([]);
                }
        "#]],
    );
}

#[test]
fn a_variable_a_call_fills_is_one_of_its_own() {
    check(
        r#"
//- /vendor/fill.php
<?php
function fill(string $from, &$into): bool {}
//- /src/Order.php
<?php
class Order
{
    private function @at@number(string $text): string
    {
        if (!fill($text, $found)) {
            throw new Exception();
        }

        return $found[1];
    }

    private function one(string $found): string
    {
        return $this->number($found);
    }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            class Order
            {
                private function one(string $found): string
                {
                    if (!fill($found, $found2)) {
                        throw new Exception();
                    }

                    return $found2[1];
                }
            }
            note: `number()` is declared to return `string` and converted its value to one; written in place, nothing does.
        "#]],
    );
}

#[test]
fn a_variable_an_array_is_taken_apart_into_is_written() {
    check_class(
        r#"    private function @at@swapped(int $a, array $row): string
    {
        [$a, $b] = [2, $a];
        foreach ([[1, 2]] as [$b, 'x' => $c]) {
            echo $c;
        }
        ['id' => $row['id']] = ['id' => $b];

        return $a . implode($row);
    }

    public function one(int $n, array $row): string
    {
        return $this->swapped($n, $row);
    }"#,
        expect![[r#"
                public function one(int $n, array $row): string
                {
                    $a = $n;
                    $row2 = $row;
                    [$a, $b] = [2, $a];
                    foreach ([[1, 2]] as [$b, 'x' => $c]) {
                        echo $c;
                    }
                    ['id' => $row2['id']] = ['id' => $b];

                    return $a . implode($row2);
                }
        "#]],
    );
}

#[test]
fn a_default_read_more_than_once_keeps_its_name() {
    check_class(
        r#"    private function @at@listed(array $only = [], ?Order $of = null, int $most = 5, bool $all = false): void
    {
        if ($all || count($only) > 0 || $of !== null) {
            echo $of->id, min($most, $most + 1);
        }
        foreach ($only as $one) { echo $one; }
    }

    public function one(): void
    {
        $this->listed();
        $this->listed(all: true);
    }"#,
        expect![[r#"
                public function one(): void
                {
                    $only = [];
                    $of = null;
                    if (false || count($only) > 0 || $of !== null) {
                        echo $of->id, min(5, 5 + 1);
                    }
                    foreach ($only as $one) { echo $one; }
                    $only = [];
                    $of = null;
                    if (true || count($only) > 0 || $of !== null) {
                        echo $of->id, min(5, 5 + 1);
                    }
                    foreach ($only as $one) { echo $one; }
                }
        "#]],
    );
}
