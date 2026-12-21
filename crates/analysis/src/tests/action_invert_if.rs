//! `actions::invert_if`: the opposite condition, and the branches the other way about.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_model::TextRange;
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::code_actions;

fn after(fixture: &str, title: &str, style: Option<&str>) -> String {
    let spec = FixtureSpec::parse(fixture);
    let mut world = World::build(&spec);
    if let Some(style) = style {
        world.set_house_style(style);
    }
    let markers = spec.markers();
    let from = markers.position("from");
    let to = match fixture.contains("@to@") {
        true => markers.position("to").offset,
        false => from.offset,
    };
    let file = world.file_id(&from.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: TextRange::new(from.offset, to),
            only: &[],
            asked: Default::default(),
            other_files: None,
            deliberate: None,
        };
        let Some(action) = code_actions(&request)
            .into_iter()
            .find(|action| action.title == title)
        else {
            return "(nothing offered)\n".to_owned();
        };
        let mut text = world.text_of(file).to_owned();
        let mut edits = action.edits.clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        for edit in edits {
            let range = usize::from(edit.range.start())..usize::from(edit.range.end());
            text.replace_range(range, &edit.text);
        }
        text
    });
    markers.assert_all_used();
    rendered
}

fn check(fixture: &str, expect: Expect) {
    expect.assert_eq(&after(fixture, "Invert if", None));
}

/// The condition of `if (<condition>) { a(); } else { b(); }` after the `if` is inverted.
fn negated(conditions: &[&str]) -> String {
    let mut out = String::new();
    for condition in conditions {
        let fixture = format!(
            "\n//- /src/app.php\n<?php\nfunction f(int $n, int $m, float $x, mixed $a, mixed $b, mixed $c, ?array $rows) {{\n    i@from@f ({condition}) {{ a(); }} else {{ b(); }}\n}}\n"
        );
        let text = after(&fixture, "Invert if", None);
        let line = text
            .lines()
            .find(|line| line.contains("if ("))
            .unwrap_or("(nothing)");
        out.push_str(&format!("{condition}\n    {}\n", line.trim()));
    }
    out
}

#[test]
fn a_condition_is_negated_where_it_is_written() {
    expect![[r#"
        $a
            if (!$a) { b(); } else { a(); }
        !$a
            if ($a) { b(); } else { a(); }
        ! $a
            if ($a) { b(); } else { a(); }
        $a === null
            if ($a !== null) { b(); } else { a(); }
        null !== $a
            if (null === $a) { b(); } else { a(); }
        $a == false
            if ($a != false) { b(); } else { a(); }
        $a <> $b
            if ($a == $b) { b(); } else { a(); }
        $n < $m
            if ($n >= $m) { b(); } else { a(); }
        $n >= 3
            if ($n < 3) { b(); } else { a(); }
        $x < $n
            if (!($x < $n)) { b(); } else { a(); }
        count($rows) > 0
            if (count($rows) <= 0) { b(); } else { a(); }
        isset($a)
            if (!isset($a)) { b(); } else { a(); }
        !isset($a, $b)
            if (isset($a, $b)) { b(); } else { a(); }
        isset($a, $b)
            if (!isset($a, $b)) { b(); } else { a(); }
        empty($rows['x)'])
            if (!empty($rows['x)'])) { b(); } else { a(); }
        $a instanceof Countable
            if (!$a instanceof Countable) { b(); } else { a(); }
        !($a instanceof Countable)
            if ($a instanceof Countable) { b(); } else { a(); }
        in_array($a, [1, 2], true)
            if (!in_array($a, [1, 2], true)) { b(); } else { a(); }
        $a ?? $b
            if (!($a ?? $b)) { b(); } else { a(); }
        ($a ?? $b)
            if (!($a ?? $b)) { b(); } else { a(); }
        $n + $m
            if (!($n + $m)) { b(); } else { a(); }
        $row = next($rows)
            if (!($row = next($rows))) { b(); } else { a(); }
        ($row = next($rows)) !== false
            if (($row = next($rows)) === false) { b(); } else { a(); }
        !$row = next($rows)
            if ($row = next($rows)) { b(); } else { a(); }
        $a xor $b
            if (!($a xor $b)) { b(); } else { a(); }
        $a and $b
            if (!($a and $b)) { b(); } else { a(); }
        isset($a) and isset($b)
            if (!(isset($a) and isset($b))) { b(); } else { a(); }
        @$a['x']
            if (@!$a['x']) { b(); } else { a(); }
        (bool) $a
            if (!((bool) $a)) { b(); } else { a(); }
        $a <=> $b
            if (!($a <=> $b)) { b(); } else { a(); }
        $a->b && $a?->c()
            if (!$a->b || !$a?->c()) { b(); } else { a(); }
    "#]]
    .assert_eq(&negated(&[
        "$a",
        "!$a",
        "! $a",
        "$a === null",
        "null !== $a",
        "$a == false",
        "$a <> $b",
        "$n < $m",
        "$n >= 3",
        "$x < $n",
        "count($rows) > 0",
        "isset($a)",
        "!isset($a, $b)",
        "isset($a, $b)",
        "empty($rows['x)'])",
        "$a instanceof Countable",
        "!($a instanceof Countable)",
        "in_array($a, [1, 2], true)",
        "$a ?? $b",
        "($a ?? $b)",
        "$n + $m",
        "$row = next($rows)",
        "($row = next($rows)) !== false",
        "!$row = next($rows)",
        "$a xor $b",
        "$a and $b",
        "isset($a) and isset($b)",
        "@$a['x']",
        "(bool) $a",
        "$a <=> $b",
        "$a->b && $a?->c()",
    ]));
}

#[test]
fn a_connective_turns_and_keeps_what_binds_to_what() {
    expect![[r#"
        $a && $b
            if (!$a || !$b) { b(); } else { a(); }
        $a || $b
            if (!$a && !$b) { b(); } else { a(); }
        !($a && $b)
            if ($a && $b) { b(); } else { a(); }
        !($a || $b) && $c
            if (($a || $b) || !$c) { b(); } else { a(); }
        $a && $b || $c
            if ((!$a || !$b) && !$c) { b(); } else { a(); }
        ($a && $b) || $c
            if ((!$a || !$b) && !$c) { b(); } else { a(); }
        $a && ($b || $c)
            if (!$a || (!$b && !$c)) { b(); } else { a(); }
        $a && !$row = next($rows)
            if (!$a || ($row = next($rows))) { b(); } else { a(); }
        $a || $b && $c && $n === 1
            if (!$a && (!$b || !$c || $n !== 1)) { b(); } else { a(); }
        ($a || $b) /* why && */ && $c === '&&'
            if ((!$a && !$b) /* why && */ || $c !== '&&') { b(); } else { a(); }
        $a && isset($b, $c)
            if (!$a || !isset($b, $c)) { b(); } else { a(); }
        $a && ($b and $c)
            if (!$a || !($b and $c)) { b(); } else { a(); }
        ($a) && ($b)
            if ((!$a) || (!$b)) { b(); } else { a(); }
        (($a && $b))
            if (((!$a || !$b))) { b(); } else { a(); }
    "#]]
    .assert_eq(&negated(&[
        "$a && $b",
        "$a || $b",
        "!($a && $b)",
        "!($a || $b) && $c",
        "$a && $b || $c",
        "($a && $b) || $c",
        "$a && ($b || $c)",
        "$a && !$row = next($rows)",
        "$a || $b && $c && $n === 1",
        "($a || $b) /* why && */ && $c === '&&'",
        "$a && isset($b, $c)",
        "$a && ($b and $c)",
        "($a) && ($b)",
        "(($a && $b))",
    ]));
}

#[test]
fn branches_change_places() {
    check(
        r#"
//- /src/app.php
<?php
function pick($order) {
    if ($ord@from@er->isPaid()) {
        // Nothing to do.
        ship($order);
    } else {
        remind($order);
    }
    done();
}
"#,
        expect![[r#"
            <?php
            function pick($order) {
                if (!$order->isPaid()) {
                    remind($order);
                } else {
                    // Nothing to do.
                    ship($order);
                }
                done();
            }
        "#]],
    );
}

#[test]
fn the_last_if_of_a_body_becomes_an_early_return() {
    check(
        r#"
//- /src/app.php
<?php
class Shop {
    public function ship(Order $order): void {
        $this->log();
        i@from@f ($order->isPaid() && !$order->isShipped()) {
            // The parcel first.
            $this->pack($order, 'two
  lines');

            if ($order->isGift()) {
                $this->wrap($order);
            }
            // Done.
        }
    }
}
"#,
        expect![[r#"
            <?php
            class Shop {
                public function ship(Order $order): void {
                    $this->log();
                    if (!$order->isPaid() || $order->isShipped()) {
                        return;
                    }

                    // The parcel first.
                    $this->pack($order, 'two
              lines');

                    if ($order->isGift()) {
                        $this->wrap($order);
                    }
                    // Done.
                }
            }
        "#]],
    );
}

#[test]
fn the_last_if_of_a_loop_goes_round_again() {
    check(
        r#"
//- /src/app.php
<?php
foreach ($orders as $order) {
    if ($order@from@ !== null) {
        ship($order);
    }
}
"#,
        expect![[r#"
            <?php
            foreach ($orders as $order) {
                if ($order === null) {
                    continue;
                }

                ship($order);
            }
        "#]],
    );
}

#[test]
fn two_ways_out_trade_places() {
    check(
        r#"
//- /src/app.php
<?php
function total(?Order $order): int {
    if ($or@from@der !== null) {
        $order->refresh();
        return $order->total;
    }

    return max(
        0,
        1,
    );
}
"#,
        expect![[r#"
            <?php
            function total(?Order $order): int {
                if ($order === null) {
                    return max(
                        0,
                        1,
                    );
                }

                $order->refresh();
                return $order->total;
            }
        "#]],
    );
}

#[test]
fn a_function_that_promises_a_value_has_no_early_return() {
    check(
        r#"
//- /src/app.php
<?php
function f($a): int {
    if ($@from@a) {
        g();
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn code_after_it_has_no_place_to_go() {
    check(
        r#"
//- /src/app.php
<?php
function f($a) {
    if ($@from@a) {
        g();
    }
    h();
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_chain_has_more_than_one_other_branch() {
    check(
        r#"
//- /src/app.php
<?php
function f($a, $b) {
    if ($@from@a) {
        g();
    } elseif ($b) {
        h();
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn the_cursor_in_a_branch_is_about_the_branch() {
    check(
        r#"
//- /src/app.php
<?php
function f($a) {
    if ($a) {
        g@from@();
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn colons_are_not_braces() {
    check(
        r#"
//- /src/app.php
<?php
function f($a) {
    if ($@from@a):
        g();
    else:
        h();
    endif;
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn the_file_itself_has_nowhere_to_return_to() {
    check(
        r#"
//- /src/app.php
<?php
if ($@from@a) {
    g();
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn the_last_branch_of_a_chain_can_turn() {
    check(
        r#"
//- /src/app.php
<?php
function f($a, $b) {
    if ($a) {
        g();
    } elseif ($@from@b) {
        h();
    } else {
        i();
    }
}
"#,
        expect![[r#"
            <?php
            function f($a, $b) {
                if ($a) {
                    g();
                } elseif (!$b) {
                    i();
                } else {
                    h();
                }
            }
        "#]],
    );
}

#[test]
fn markup_after_it_is_output_a_return_would_lose() {
    check(
        r#"
//- /src/app.php
<?php
function nav($next) {
    if ($ne@from@xt) {
        printf('<a>%s</a>', $next);
    }
    ?>
    </nav>
    <?php
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}
