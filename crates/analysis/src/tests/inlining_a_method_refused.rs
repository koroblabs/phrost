//! `method_inlining`: what keeps a method where it is, or has to be said about it going.

use expect_test::expect;

use super::inlining_a_method::{check, inlined};

#[test]
fn what_only_its_own_class_can_reach_stays_there() {
    let calls = |member: &str, body: &str| {
        inlined(&format!(
            "\n//- /src/a.php\n<?php\nclass Base {{ {member} public function @at@f() {{ return {body}; }} }}\nclass Child extends Base {{ function g() {{ return $this->f(); }} }}\n"
        ))
    };
    let mut out = String::new();
    for (member, body) in [
        ("private $n;", "$this->n"),
        ("protected $n;", "$this->n"),
        ("public $n;", "$this->n"),
        ("const N = 1;", "self::N"),
        ("const N = 1;", "static::N"),
        ("", "__CLASS__"),
    ] {
        out.push_str(&calls(member, body));
    }
    expect![[r#"
        refused: Its body uses `n`, which is private and cannot be reached from here.
        src/a.php: f
        //- src/a.php
        <?php
        class Base { protected $n;  }
        class Child extends Base { function g() { return $this->n; } }
        //- src/a.php
        <?php
        class Base { public $n;  }
        class Child extends Base { function g() { return $this->n; } }
        //- src/a.php
        <?php
        class Base { const N = 1;  }
        class Child extends Base { function g() { return Base::N; } }
        refused: `static` in its body is the class it was called on.
        src/a.php: f
        refused: `__CLASS__` in its body is about the class it is in.
        src/a.php: f
    "#]]
    .assert_eq(&out);
}

#[test]
fn a_method_that_answers_to_somebody_else_is_not_offered() {
    let mut out = String::new();
    for members in [
        "abstract class A { abstract function @at@f(); }",
        "interface I { function f(); } class A implements I { function @at@f() { return 1; } }",
        "class A { function @at@f() { return 1; } } class B extends A { function f() { return 2; } }",
        "class A { function @at@__toString() { return 'a'; } }",
        "class A { #[Route('/a')] function @at@f() { return 1; } }",
        "class A { function @at@f() { yield 1; } }",
        "class A { function @at@f() { return func_get_args(); } }",
        "class A { function @at@f() { static $n = 0; return $n; } }",
        "class A { function @at@f(&$n) { $n = 1; } }",
        "class A { function @at@f(...$n) { return $n; } }",
        "class A { function @at@f($n) { if ($n) { return 1; } } }",
        "class A { function @at@f($n) { if ($n) { $m = 1; } return $m; } }",
        "class A { function @at@f() {} }",
    ] {
        out.push_str(&inlined(&format!("\n//- /src/a.php\n<?php\n{members}\n")));
    }
    expect![[r#"
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
        (nothing offered)
    "#]]
    .assert_eq(&out);
}

#[test]
fn a_use_that_is_no_call_refuses_it_all() {
    let mut out = String::new();
    for call in [
        "[$this, 'f']",
        "$this->f(...)",
        "$this->f(...$all)",
        "$this?->f(1)",
        "$other->f(1)",
        "1",
    ] {
        out.push_str(&format!(
            "{call}: {}",
            inlined(&format!(
                "\n//- /src/a.php\n<?php\nclass A {{ function @at@f($n) {{ return $n; }}\n    function g($other, $all) {{ return {call}; }} }}\n"
            ))
        ));
    }
    out.push_str(&inlined(
        "\n//- /src/a.php\n<?php\nclass A { function @at@f($n) { return $n ? $this->f($n - 1) : 0; } function g() { return $this->f(1); } }\n",
    ));
    expect![[r#"
        [$this, 'f']: refused: `f()` is named here rather than called, and what would call it then cannot be seen.
        src/a.php: f
        $this->f(...): refused: `f()` is named here rather than called, and what would call it then cannot be seen.
        src/a.php: f
        $this->f(...$all): refused: This call spreads an array over the parameters.
        src/a.php: f
        $this?->f(1): refused: `?->` runs nothing at all on null, and its code would.
        src/a.php: f
        $other->f(1): refused: Nothing in this project's code calls `f()`, so there is nowhere to put it.
        1: refused: Nothing in this project's code calls `f()`, so there is nowhere to put it.
        refused: It calls itself.
        src/a.php: f
    "#]].assert_eq(&out);
}

#[test]
fn what_nothing_calls_has_nowhere_to_go() {
    check(
        "\n//- /src/a.php\n<?php\nclass A { function @at@f() { return 1; } }\n",
        expect![[r#"
            refused: Nothing in this project's code calls `f()`, so there is nowhere to put it.
        "#]],
    );
}

#[test]
fn a_name_worked_out_as_it_runs_is_told_about() {
    check(
        r#"
//- /src/Base.php
<?php
class Base
{
    public function any(string $type) { return $this->{'type' . $type}(); }
}
//- /src/Order.php
<?php
class Order extends Base
{
    public function @at@typeInt() { return 'int'; }
    public function one() { return $this->typeInt(); }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            class Order extends Base
            {
                public function one() { return 'int'; }
            }
            note: Its class calls a method by a name it works out as it runs: check that it is never `typeInt`.
        "#]],
    );
}

/// The line of a method another class calls, where the properties are only for the class to write.
fn from_outside(line: &str) -> String {
    let out = inlined(&format!(
        r#"
//- /src/Order.php
<?php
class Order
{{
    public private(set) int $total = 0;
    public private(set) array $lines = [];
    public readonly int $id;

    public function @at@change(int $by): void
    {{
        {line}
    }}
}}
//- /src/Page.php
<?php
class Page
{{
    public function show(Order $order): void
    {{
        $order->change(2);
    }}
}}
"#
    ));
    let written = out
        .lines()
        .skip_while(|line| !line.contains("function show"))
        .nth(2)
        .or_else(|| out.lines().next())
        .unwrap_or_default();
    format!("{line} => {}\n", written.trim())
}

#[test]
fn what_writes_a_property_only_its_class_may_write_stays_in_the_class() {
    let table: String = [
        "$this->total = $by;",
        "$this->total += $by;",
        "$this->total++;",
        "$this->lines[] = $by;",
        "$this->lines['a']['b'] = $by;",
        "[$this->total, $rest] = [$by, 1];",
        "unset($this->lines[$by]);",
        "foreach ([1, $by] as $this->total) {}",
        "$this->id = $by;",
        "$copy = clone($this, ['total' => $by]);",
        "echo $this->total + $this->id + $by;",
        "echo $this->lines[$by];",
    ]
    .into_iter()
    .map(from_outside)
    .collect();
    expect![[r#"
        $this->total = $by; => refused: Its body writes `total`, which nothing here may write.
        $this->total += $by; => refused: Its body writes `total`, which nothing here may write.
        $this->total++; => refused: Its body writes `total`, which nothing here may write.
        $this->lines[] = $by; => refused: Its body writes `lines`, which nothing here may write.
        $this->lines['a']['b'] = $by; => refused: Its body writes `lines`, which nothing here may write.
        [$this->total, $rest] = [$by, 1]; => refused: Its body writes `total`, which nothing here may write.
        unset($this->lines[$by]); => refused: Its body writes `lines`, which nothing here may write.
        foreach ([1, $by] as $this->total) {} => refused: Its body writes `total`, which nothing here may write.
        $this->id = $by; => refused: Its body writes `id`, which nothing here may write.
        $copy = clone($this, ['total' => $by]); => refused: Its body writes `total`, which nothing here may write.
        echo $this->total + $this->id + $by; => echo $order->total + $order->id + 2;
        echo $this->lines[$by]; => echo $order->lines[2];
    "#]].assert_eq(&table);
}

/// The class that uses the trait is where such a call is written, and it may be in a third file.
#[test]
fn a_name_worked_out_by_whoever_uses_the_trait_is_told_about() {
    check(
        r#"
//- /src/Replaces.php
<?php
trait Replaces
{
    protected function @at@replaceMin($text) { return $text . '!'; }
    protected function replaceMax($text) { return $this->replaceMin($text); }
}
//- /src/Calls.php
<?php
trait Calls
{
    public function replaced($rule, $text) { return $this->{'replace' . $rule}($text); }
}
//- /src/Validator.php
<?php
class Validator { use Replaces, Calls; }
"#,
        expect![[r#"
            //- src/Replaces.php
            <?php
            trait Replaces
            {
                protected function replaceMax($text) { return $text . '!'; }
            }
            note: Its class calls a method by a name it works out as it runs: check that it is never `replaceMin`.
        "#]],
    );
}

#[test]
fn a_body_that_counts_the_calls_above_it_stays() {
    check(
        r#"
//- /src/Order.php
<?php
class Order
{
    private function @at@caller() { return debug_backtrace(0, 2)[1]['function']; }
    public function one() { return $this->caller(); }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}
