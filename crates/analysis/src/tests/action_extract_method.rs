//! `actions::extract_method`: selected code moved into a private method.
//!
//! The *file the edits produce* is snapshotted, because the call and the method are only right
//! together. Half of these are refusals, and each is a program that would do something else.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_model::TextRange;
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::code_actions;

fn extracted(fixture: &str) -> String {
    extracted_in_style(fixture, None)
}

fn extracted_in_style(fixture: &str, style: Option<&str>) -> String {
    let spec = FixtureSpec::parse(fixture);
    let mut world = World::build(&spec);
    if let Some(style) = style {
        world.set_house_style(style);
    }
    let markers = spec.markers();
    let from = markers.position("from");
    let selected = TextRange::new(from.offset, markers.position("to").offset);
    let file = world.file_id(&from.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: selected,
            only: &[],
            asked: Default::default(),
            other_files: None,
            deliberate: None,
        };
        let Some(action) = code_actions(&request)
            .into_iter()
            .find(|action| action.title.starts_with("Extract method"))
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

/// The class's text after the extraction, for a class around `body`, the body of one method.
fn check(signature: &str, body: &str, expect: Expect) {
    let fixture = format!(
        r#"
//- /src/Order.php
<?php
namespace App;

class Order
{{
    public function total(): int {{ return 1; }}
    public function paid(): bool {{ return true; }}
}}
//- /src/Unpaid.php
<?php
namespace App;

class Unpaid extends \Exception {{}}
//- /src/Mail.php
<?php
namespace App\Mail;

class Mail
{{
    public function send(int $times, string $to): void {{}}
    public function fill(array &$into): void {{}}
}}
//- /src/Desk.php
<?php
namespace App;

use App\Mail\Mail;

class Desk
{{
    {signature}
    {{
{body}
    }}
}}
"#
    );
    let whole = extracted(&fixture);
    let from = whole.find("class Desk\n{\n").map_or(0, |at| at + 13);
    expect.assert_eq(&whole[from..]);
}

#[test]
fn what_is_read_goes_in_and_what_is_wanted_after_comes_back() {
    check(
        "/** @param list<Order> $orders */\n    public function run(array $orders, Mail $mail): void",
        r#"        $rate = 2;
        @from@$sum = 0;
        foreach ($orders as $order) {
            $sum += $order->total() * $rate;
        }@to@
        $mail->send($sum, 'desk');"#,
        expect![[r#"
                /** @param list<Order> $orders */
                public function run(array $orders, Mail $mail): void
                {
                    $rate = 2;
                    $sum = $this->buildSum($orders, $rate);
                    $mail->send($sum, 'desk');
                }

                /**
                 * Builds sum.
                 *
                 * @param array<int, Order> $orders The orders.
                 */
                private function buildSum(array $orders, int $rate): int
                {
                    $sum = 0;
                    foreach ($orders as $order) {
                        $sum += $order->total() * $rate;
                    }

                    return $sum;
                }
            }
        "#]],
    );
}

#[test]
fn nothing_comes_back_where_nothing_is_read_after() {
    check(
        "public function run(?Order $order, Mail $mail): void",
        r#"        if ($order === null) {
            return;
        }
@from@        // One letter each.
        $times = $order->total();
        $mail->send($times, 'desk');
@to@        $mail->send(1, 'done');"#,
        expect![[r#"
                public function run(?Order $order, Mail $mail): void
                {
                    if ($order === null) {
                        return;
                    }
                    $this->extracted($order, $mail);
                    $mail->send(1, 'done');
                }

                private function extracted(Order $order, Mail $mail): void
                {
                    // One letter each.
                    $times = $order->total();
                    $mail->send($times, 'desk');
                }
            }
        "#]],
    );
}

#[test]
fn several_locals_come_back_together() {
    check(
        "public function run(Order $order, Mail $mail): void",
        r#"        @from@$times = $order->total();
        $to = $order->paid() ? 'desk' : 'till';@to@
        $mail->send($times, $to);"#,
        expect![[r#"
                public function run(Order $order, Mail $mail): void
                {
                    [$times, $to] = $this->extracted($order);
                    $mail->send($times, $to);
                }

                /**
                 * Describe what this does.
                 *
                 * @return array{int, string} The array.
                 */
                private function extracted(Order $order): array
                {
                    $times = $order->total();
                    $to = $order->paid() ? 'desk' : 'till';

                    return [$times, $to];
                }
            }
        "#]],
    );
}

#[test]
fn code_that_always_returns_is_returned() {
    check(
        "public function run(Order $order): int",
        r#"        $rate = 2;
        @from@if ($order->paid()) {
            return 0;
        }
        return $order->total() * $rate;@to@"#,
        expect![[r#"
                public function run(Order $order): int
                {
                    $rate = 2;
                    return $this->extracted($order, $rate);
                }

                private function extracted(Order $order, int $rate): int
                {
                    if ($order->paid()) {
                        return 0;
                    }
                    return $order->total() * $rate;
                }
            }
        "#]],
    );
}

#[test]
fn a_bare_return_at_the_end_of_the_body_is_only_a_way_out() {
    check(
        "public function run(Order $order, Mail $mail): void",
        r#"        $mail->send(1, 'start');
        @from@if ($order->paid()) {
            return;
        }
        $mail->send(2, 'end');@to@"#,
        expect![[r#"
                public function run(Order $order, Mail $mail): void
                {
                    $mail->send(1, 'start');
                    $this->extracted($order, $mail);
                }

                private function extracted(Order $order, Mail $mail): void
                {
                    if ($order->paid()) {
                        return;
                    }
                    $mail->send(2, 'end');
                }
            }
        "#]],
    );
}

#[test]
fn an_expression_is_returned_from_where_it_stood() {
    check(
        "public function run(Order $order, Mail $mail): void",
        r#"        $mail->send(@from@$order->total() * 2@to@, 'desk');"#,
        expect![[r#"
                public function run(Order $order, Mail $mail): void
                {
                    $mail->send($this->value($order), 'desk');
                }

                private function value(Order $order): int
                {
                    return $order->total() * 2;
                }
            }
        "#]],
    );
}

#[test]
fn a_static_method_gets_a_static_one() {
    check(
        "public static function run(Order $order): int",
        r#"        @from@$total = $order->total();@to@
        return $total;"#,
        expect![[r#"
                public static function run(Order $order): int
                {
                    $total = self::buildTotal($order);
                    return $total;
                }

                private static function buildTotal(Order $order): int
                {
                    return $order->total();
                }
            }
        "#]],
    );
}

#[test]
fn a_running_total_goes_in_and_comes_back_on_every_pass() {
    check(
        "/** @param list<Order> $orders */\n    public function run(array $orders): int",
        r#"        $sum = 0;
        foreach ($orders as $order) {
            @from@$sum += $order->total();@to@
        }
        return $sum;"#,
        expect![[r#"
                /** @param list<Order> $orders */
                public function run(array $orders): int
                {
                    $sum = 0;
                    foreach ($orders as $order) {
                        $sum = $this->buildSum($sum, $order);
                    }
                    return $sum;
                }

                private function buildSum(int $sum, Order $order): int
                {
                    $sum += $order->total();

                    return $sum;
                }
            }
        "#]],
    );
}

#[test]
fn a_value_the_next_pass_reads_above_comes_back() {
    check(
        "/** @param list<Order> $orders */\n    public function run(array $orders, Mail $mail): void",
        r#"        $last = 0;
        foreach ($orders as $order) {
            $mail->send($last, 'desk');
            @from@$last = $order->total();@to@
        }"#,
        expect![[r#"
                /** @param list<Order> $orders */
                public function run(array $orders, Mail $mail): void
                {
                    $last = 0;
                    foreach ($orders as $order) {
                        $mail->send($last, 'desk');
                        $last = $this->buildLast($order);
                    }
                }

                private function buildLast(Order $order): int
                {
                    return $order->total();
                }
            }
        "#]],
    );
}

#[test]
fn a_by_reference_parameter_stays_one() {
    check(
        "public function run(array &$form, Order $order): void",
        r#"        @from@$form['total'] = $order->total();
        $form['paid'] = $order->paid();@to@
        $form['done'] = true;"#,
        expect![[r#"
                public function run(array &$form, Order $order): void
                {
                    $this->extracted($form, $order);
                    $form['done'] = true;
                }

                private function extracted(array &$form, Order $order): void
                {
                    $form['total'] = $order->total();
                    $form['paid'] = $order->paid();
                }
            }
        "#]],
    );
}

#[test]
fn a_local_a_call_fills_comes_back() {
    check(
        "public function run(Mail $mail): int",
        r#"        $rows = [];
        @from@$mail->fill($rows);@to@
        return count($rows);"#,
        expect![[r#"
                public function run(Mail $mail): int
                {
                    $rows = [];
                    $rows = $this->buildRows($mail, $rows);
                    return count($rows);
                }

                private function buildRows(Mail $mail, array $rows): array
                {
                    $mail->fill($rows);

                    return $rows;
                }
            }
        "#]],
    );
}

#[test]
fn the_lines_of_a_string_keep_their_place() {
    check(
        "public function run(Order $order, Mail $mail): void",
        r#"        if ($order->paid()) {
            @from@$to = 'one
        two';
            $mail
                ->send(1, $to);@to@
        }"#,
        expect![[r#"
                public function run(Order $order, Mail $mail): void
                {
                    if ($order->paid()) {
                        $this->extracted($mail);
                    }
                }

                private function extracted(Mail $mail): void
                {
                    $to = 'one
                    two';
                    $mail
                        ->send(1, $to);
                }
            }
        "#]],
    );
}

/// Each pair is one body that must not be offered and the same one with what makes it wrong taken
/// out, which must -- a refusal that would have been silent anyway proves nothing.
#[test]
fn what_a_call_cannot_stand_in_for_is_not_offered() {
    let pairs = [
        (
            "@from@$a = $order->to@to@tal();\n        return $a;",
            "@from@$a = $order->total();@to@\n        return $a;",
        ),
        // Returning on some paths, and on all of them.
        (
            "@from@if ($order->paid()) {\n            return 0;\n        }@to@\n        return 1;",
            "@from@if ($order->paid()) {\n            return 0;\n        }\n        return 1;@to@",
        ),
        (
            "foreach ([1, 2] as $one) {\n            @from@if ($one > 1) {\n                break;\n            }@to@\n        }\n        return 1;",
            "foreach ([1, 2] as $one) {\n            @from@if ($one > 1) {\n                $order->total();\n            }@to@\n        }\n        return 1;",
        ),
        (
            "foreach ([1, 2] as $one) {\n            @from@foreach ([1] as $two) {\n                break 2;\n            }@to@\n        }\n        return 1;",
            "foreach ([1, 2] as $one) {\n            @from@foreach ([1] as $two) {\n                break;\n            }@to@\n        }\n        return 1;",
        ),
        (
            "@from@yield $order;@to@\n        return 1;",
            "@from@echo 'yield';@to@\n        return 1;",
        ),
        (
            "@from@$a = func_get_args();@to@\n        return count($a);",
            "@from@$a = [$order];@to@\n        return count($a);",
        ),
        // Given a value on one path only: nothing to hand back on the other.
        (
            "@from@if ($order->paid()) {\n            $a = 1;\n        }@to@\n        return $a ?? 0;",
            "$a = 0;\n        @from@if ($order->paid()) {\n            $a = 1;\n        }@to@\n        return $a ?? 0;",
        ),
        // And the same going in.
        (
            "if ($order->paid()) {\n            $a = 1;\n        }\n        @from@$b = isset($a);@to@\n        return (int) $b;",
            "$a = null;\n        if ($order->paid()) {\n            $a = 1;\n        }\n        @from@$b = isset($a);@to@\n        return (int) $b;",
        ),
        // A handler reads what was assigned before the throw.
        (
            "$a = 0;\n        try {\n            @from@$a = 1;\n            $order->total();@to@\n        } catch (\\Throwable) {\n        }\n        return $a;",
            "$a = 0;\n        try {\n            @from@$a = 1;\n            $order->total();@to@\n        } catch (\\Throwable) {\n            return 0;\n        }\n        return $a;",
        ),
        (
            "extract(['a' => 1]);\n        @from@$b = $order->total();@to@\n        return $b;",
            "abs(1);\n        @from@$b = $order->total();@to@\n        return $b;",
        ),
        (
            "$b = @from@($a = $order->total()) + 1@to@;\n        return $a + $b;",
            "$b = @from@$order->total() + 1@to@;\n        return $b;",
        ),
        (
            "@from@$order->rows@to@ = 1;\n        return 1;",
            "$b = @from@$order->rows@to@;\n        return 1;",
        ),
        (
            "$f = function () use ($order) {\n            @from@$a = $order->total();@to@\n            return $a;\n        };\n        return $f();",
            "@from@$f = function () use ($order) {\n            $a = $order->total();\n            return $a;\n        };@to@\n        return $f();",
        ),
        (
            "$b = \"{@from@$order->total()@to@}\";\n        return 1;",
            "$b = '' . @from@$order->total()@to@;\n        return 1;",
        ),
        (
            "goto end;\n        end:\n        @from@$b = $order->total();@to@\n        return $b;",
            "@from@$b = $order->total();@to@\n        return $b;",
        ),
        // Tied to another name in there, and written through afterwards.
        (
            "$a = [1, 2];\n        @from@$b = &$a[0];@to@\n        $b = 5;\n        return $a;",
            "$a = [1, 2];\n        @from@$b = &$a[0];\n        $b = 5;@to@\n        return 1;",
        ),
        (
            "$a = [1, 2];\n        @from@foreach ($a as &$b) {\n            $b++;\n        }@to@\n        foreach ([3] as $b) {\n        }\n        return $a;",
            "$a = [1, 2];\n        @from@foreach ($a as &$b) {\n            $b++;\n        }@to@\n        unset($b);\n        return $a;",
        ),
        (
            "$a = 1;\n        @from@unset($a);@to@\n        return $a;",
            "$a = 1;\n        @from@unset($a);@to@\n        return 1;",
        ),
    ];
    let offered = |body: &str| {
        let fixture = format!(
            "\n//- /src/Order.php\n<?php\nnamespace App;\n\nclass Order\n{{\n    public $rows;\n    public function total(): int {{ return 1; }}\n    public function paid(): bool {{ return true; }}\n}}\n//- /src/Desk.php\n<?php\nnamespace App;\n\nclass Desk\n{{\n    public function run(Order $order)\n    {{\n        {body}\n    }}\n}}\n"
        );
        extracted(&fixture) != "(nothing offered)\n"
    };
    let mut wrong = Vec::new();
    for (refused, control) in pairs {
        if offered(refused) {
            wrong.push(format!("offered: {refused}"));
        }
        if !offered(control) {
            wrong.push(format!("silent: {control}"));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// Two names for one value stay two names: the method is handed the reference.
#[test]
fn a_loop_variable_by_reference_is_handed_over_by_reference() {
    check(
        "/** @param list<int> $rows */\n    public function run(array $rows): array",
        r#"        foreach ($rows as &$row) {
            @from@$row = $row * 2;@to@
        }
        unset($row);
        return $rows;"#,
        expect![[r#"
                /** @param list<int> $rows */
                public function run(array $rows): array
                {
                    foreach ($rows as &$row) {
                        $this->extracted($row);
                    }
                    unset($row);
                    return $rows;
                }

                private function extracted(int &$row): void
                {
                    $row = $row * 2;
                }
            }
        "#]],
    );
}

#[test]
fn a_record_is_described_and_a_union_the_method_declared_is_kept() {
    check(
        "public function run(int|string $id, ?Order $order): array",
        r#"        $row = ['id' => $id, 'status' => 'new'];
        @from@$row['total'] = $order?->total();
        $key = $id . ':' . $row['status'];@to@
        return [$row, $key];"#,
        expect![[r#"
                public function run(int|string $id, ?Order $order): array
                {
                    $row = ['id' => $id, 'status' => 'new'];
                    [$row, $key] = $this->extracted($row, $order, $id);
                    return [$row, $key];
                }

                /**
                 * Describe what this does.
                 *
                 * @param array{id: int|string, status: string} $row The row.
                 * @return array{array{id: int|string, status: string, total: ?int}, string} The array.
                 */
                private function extracted(array $row, ?Order $order, int|string $id): array
                {
                    $row['total'] = $order?->total();
                    $key = $id . ':' . $row['status'];

                    return [$row, $key];
                }
            }
        "#]],
    );
}

#[test]
fn what_it_throws_and_what_it_hides_go_along() {
    check(
        "/**\n     * @param list<Order> $orders\n     */\n    public function run(array $orders, #[\\SensitiveParameter] string $key): void",
        r#"        try {
            @from@foreach ($orders as $order) {
                if (!$order->paid() || $key === '') {
                    throw new Unpaid();
                }
            }@to@
        } catch (Unpaid) {
        }"#,
        expect![[r#"
                /**
                 * @param list<Order> $orders
                 */
                public function run(array $orders, #[\SensitiveParameter] string $key): void
                {
                    try {
                        $this->extracted($orders, $key);
                    } catch (Unpaid) {
                    }
                }

                /**
                 * Describe what this does.
                 *
                 * @param array<int, Order> $orders The orders.
                 * @throws \App\Unpaid Thrown when the operation fails.
                 */
                private function extracted(array $orders, #[\SensitiveParameter] string $key): void
                {
                    foreach ($orders as $order) {
                        if (!$order->paid() || $key === '') {
                            throw new Unpaid();
                        }
                    }
                }
            }
        "#]],
    );
}

/// Every method documented whatever it says, the brace beside the name and two spaces a level.
#[test]
fn a_drupal_project_gets_its_own_layout() {
    let whole = extracted_in_style(
        r#"
//- /src/Desk.php
<?php
namespace App;

class Desk {

  public function run(array $row, $raw): string {
    @from@$title = trim((string) $row['title']);
    $label = $raw . $title;@to@
    return $label;
  }

}
"#,
        Some("drupal"),
    );
    expect![[r#"
        <?php
        namespace App;

        class Desk {

          public function run(array $row, $raw): string {
            $label = $this->buildLabel($row, $raw);
            return $label;
          }

          /**
           * Builds label.
           *
           * @param array $row
           *   The row.
           * @param mixed $raw
           *   The raw.
           *
           * @return string
           *   The string.
           */
          private function buildLabel(array $row, $raw): string {
            $title = trim((string) $row['title']);
            return $raw . $title;
          }

        }
    "#]]
    .assert_eq(&whole);
}

/// `never`, or the guard around it stops ruling anything out.
#[test]
fn code_that_only_throws_never_returns() {
    check(
        "public function run(?Order $order): int",
        r#"        if ($order === null) {
            @from@throw new Unpaid();@to@
        }
        return $order->total();"#,
        expect![[r#"
                public function run(?Order $order): int
                {
                    if ($order === null) {
                        $this->extracted();
                    }
                    return $order->total();
                }

                /**
                 * Describe what this does.
                 *
                 * @return never Describe it.
                 * @throws \App\Unpaid Thrown when the operation fails.
                 */
                private function extracted(): void
                {
                    throw new Unpaid();
                }
            }
        "#]],
    );
}

/// Null until something writes it, whatever the writes below would say it is.
#[test]
fn a_static_goes_by_reference_and_without_a_type() {
    check(
        "public function run(): array",
        r#"        static $rows;
        @from@if (!isset($rows)) {
            $rows = [1, 2];
        }@to@
        return $rows;"#,
        expect![[r#"
                public function run(): array
                {
                    static $rows;
                    $this->extracted($rows);
                    return $rows;
                }

                private function extracted(&$rows): void
                {
                    if (!isset($rows)) {
                        $rows = [1, 2];
                    }
                }
            }
        "#]],
    );
}

/// A class's own method wins over its trait's, so the call would reach that one.
#[test]
fn a_name_a_user_of_the_trait_has_is_taken() {
    let whole = extracted(
        r#"
//- /src/Totals.php
<?php
namespace App;

trait Totals
{
    public function run(int $a): int
    {
        @from@$total = $a * 2;@to@
        return $total;
    }
}
//- /src/Desk.php
<?php
namespace App;

class Desk
{
    use Totals;
    private function buildTotal(): string { return ''; }
}
"#,
    );
    expect![[r#"
        <?php
        namespace App;

        trait Totals
        {
            public function run(int $a): int
            {
                $total = $this->buildTotal2($a);
                return $total;
            }

            private function buildTotal2(int $a): int
            {
                return $a * 2;
            }
        }
    "#]]
    .assert_eq(&whole);
}

/// Both paths: the value it was given and the one the branch put there.
#[test]
fn a_type_read_right_behind_a_branch_is_not_the_branchs() {
    check(
        "public function run(string $to, ?Order $order, Mail $mail): void",
        r#"        $paid = $order;
        @from@if ($to === '') {
            $paid = null;
        }@to@
        var_dump($paid);"#,
        expect![[r#"
                public function run(string $to, ?Order $order, Mail $mail): void
                {
                    $paid = $order;
                    $paid = $this->buildPaid($to, $paid);
                    var_dump($paid);
                }

                private function buildPaid(string $to, ?Order $paid): ?Order
                {
                    if ($to === '') {
                        $paid = null;
                    }

                    return $paid;
                }
            }
        "#]],
    );
}
