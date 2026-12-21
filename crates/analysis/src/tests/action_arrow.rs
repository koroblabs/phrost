//! `actions::arrow_function`: a closure that only returns, written as `fn`.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::code_actions;

fn check(fixture: &str, expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build_with(&spec, |world| world.set_template_suffix(".tpl.php"));
    let position = spec.markers().position("at");
    let file = world.file_id(&position.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[],
            asked: Default::default(),
            other_files: None,
            deliberate: None,
        };
        let Some(action) = code_actions(&request)
            .into_iter()
            .find(|action| action.title == "Convert to an arrow function")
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

    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}

#[test]
fn a_returning_closure_loses_its_use_clause() {
    check(
        r#"
//- /src/app.php
<?php
$y = 2;
$add = func@at@tion (int $x) use ($y): int {
    return $x + $y;
};
"#,
        expect![[r#"
            <?php
            $y = 2;
            $add = fn (int $x): int => $x + $y;
        "#]],
    );
}

#[test]
fn static_attributes_and_references_are_kept_as_written() {
    check(
        r#"
//- /src/app.php
<?php
$first = #[Tag('function use (')] static func@at@tion &(array &$rows = [')']) : ?int {
    return $rows[0] ?? null;
};
"#,
        expect![[r#"
            <?php
            $first = #[Tag('function use (')] static fn &(array &$rows = [')']) : ?int => $rows[0] ?? null;
        "#]],
    );
}

#[test]
fn a_cursor_in_the_use_clause_offers_it() {
    check(
        r#"
//- /src/app.php
<?php
$y = 2;
$all = array_map(function ($x) use (@at@$y) { return "$x-{$y}"; }, [1]);
"#,
        expect![[r#"
            <?php
            $y = 2;
            $all = array_map(fn ($x) => "$x-{$y}", [1]);
        "#]],
    );
}

#[test]
fn a_nested_arrow_function_mentions_a_capture() {
    check(
        r#"
//- /src/app.php
<?php
$y = 2;
$f = func@at@tion (array $xs) use ($y) { return array_map(fn ($x) => $x + $y, $xs); };
"#,
        expect![[r#"
            <?php
            $y = 2;
            $f = fn (array $xs) => array_map(fn ($x) => $x + $y, $xs);
        "#]],
    );
}

fn refused(fixture: &str) {
    check(
        fixture,
        expect![[r#"
        (nothing offered)
    "#]],
    );
}

#[test]
fn a_second_statement_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (int $x) {
    echo $x;
    return $x;
};
"#,
    );
}

#[test]
fn a_body_that_does_not_return_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (int $x) {
    strlen($x);
};
"#,
    );
}

#[test]
fn a_bare_return_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion () {
    return;
};
"#,
    );
}

#[test]
fn a_by_reference_capture_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$y = 2;
$f = func@at@tion () use (&$y) {
    return $y;
};
"#,
    );
}

#[test]
fn a_comment_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion () {
    // the answer
    return 42;
};
"#,
    );
}

#[test]
fn an_assignment_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (int $x) {
    return $x = 1;
};
"#,
    );
}

#[test]
fn an_increment_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (int $x) {
    return $x++;
};
"#,
    );
}

#[test]
fn a_variable_nothing_captures_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$y = 2;
$f = func@at@tion () {
    return $y ?? 1;
};
"#,
    );
}

#[test]
fn a_capture_the_expression_never_mentions_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$y = 2;
$f = func@at@tion () use ($y) {
    return compact('y');
};
"#,
    );
}

#[test]
fn a_void_return_type_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (): void {
    return strlen('a');
};
"#,
    );
}

#[test]
fn a_never_return_type_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion (): never {
    return exit(1);
};
"#,
    );
}

#[test]
fn an_operator_after_the_closure_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = func@at@tion () {
    return null;
} ?: null;
"#,
    );
}

#[test]
fn a_cursor_in_the_body_is_not_the_header() {
    refused(
        r#"
//- /src/app.php
<?php
$f = function () {
    return 4@at@2;
};
"#,
    );
}

#[test]
fn a_template_is_refused() {
    refused(
        r#"
//- /src/app.tpl.php
<?php
$f = func@at@tion () {
    return 1;
};
"#,
    );
}
