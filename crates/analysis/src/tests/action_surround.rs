//! `actions::surround`: a `try` around code, with a `catch` for what it throws.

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

const TITLE: &str = "Surround with try/catch";

fn check(body: &str, expect: Expect) {
    check_in(body, None, expect);
}

/// The caller's file after the edit, for a method of a shop around `body`.
fn check_in(body: &str, style: Option<&str>, expect: Expect) {
    let fixture = format!(
        r#"
//- /src/Till.php
<?php
namespace App\Till;

class Till
{{
    /**
     * @throws \App\Failure\Jammed
     */
    public function open(): Drawer {{}}

    /**
     * @throws \App\Failure\Broken
     * @throws \App\Failure\Jammed
     */
    public function close(): void {{}}

    /** @throws \RuntimeException */
    public function count(): int {{ return 1; }}

    public function name(): string {{ return ''; }}
}}
//- /src/Failure.php
<?php
namespace App\Failure;

class Broken extends \Exception {{}}
class Jammed extends Broken {{}}
//- /src/Shop.php
<?php
namespace App;

use App\Till\Till;

class Shop
{{
    public function day(Till $till): void
    {{
{body}
    }}
}}
"#
    );
    let text = after(&fixture, TITLE, style);
    let (_, shown) = text.split_once("namespace App;\n\n").unwrap_or(("", &text));
    expect.assert_eq(shown);
}

#[test]
fn a_call_that_throws_offers_its_exception() {
    check(
        r#"        $till->op@from@en();
        $till->name();"#,
        expect![[r#"
            use App\Failure\Jammed;
            use App\Till\Till;

            class Shop
            {
                public function day(Till $till): void
                {
                    try {
                        $till->open();
                    } catch (Jammed $e) {
                        throw $e;
                    }
                    $till->name();
                }
            }
        "#]],
    );
}

#[test]
fn drupal_starts_the_handler_on_a_line_of_its_own() {
    check_in(
        r#"        $till->op@from@en();"#,
        Some("drupal"),
        expect![[r#"
            use App\Failure\Jammed;
            use App\Till\Till;

            class Shop
            {
                public function day(Till $till): void
                {
                    try {
                        $till->open();
                    }
                    catch (Jammed $e) {
                        throw $e;
                    }
                }
            }
        "#]],
    );
}

#[test]
fn a_parent_catches_for_its_children() {
    check(
        r#"        @from@// Everything.
        $till->open();

        if ($till->count() > 1) {
            $till->close(); // The last thing.
        }@to@ // Said why.
        $till->name();"#,
        expect![[r#"
            use App\Failure\Broken;
            use App\Till\Till;

            class Shop
            {
                public function day(Till $till): void
                {
                    try {
                        // Everything.
                        $till->open();

                        if ($till->count() > 1) {
                            $till->close(); // The last thing.
                        } // Said why.
                    } catch (\RuntimeException | Broken $e) {
                        throw $e;
                    }
                    $till->name();
                }
            }
        "#]],
    );
}

#[test]
fn a_selection_that_throws_nothing_known_is_still_wrapped() {
    check(
        r#"        @from@$name = $till->name();@to@"#,
        expect![[r#"
        use App\Till\Till;

        class Shop
        {
            public function day(Till $till): void
            {
                try {
                    $name = $till->name();
                } catch (\Exception $e) {
                    throw $e;
                }
            }
        }
    "#]],
    );
}

#[test]
fn a_string_across_lines_is_left_where_it_is() {
    check(
        r#"        @from@$name = $till->name();
        $text = <<<TEXT
          Dear {$name},
        {$name}
          bye
          TEXT;@to@"#,
        expect![[r#"
            use App\Till\Till;

            class Shop
            {
                public function day(Till $till): void
                {
                    try {
                        $name = $till->name();
                        $text = <<<TEXT
                          Dear {$name},
                        {$name}
                          bye
                          TEXT;
                    } catch (\Exception $e) {
                        throw $e;
                    }
                }
            }
        "#]],
    );
}

#[test]
fn a_call_that_throws_nothing_is_no_place_for_one() {
    check(
        r#"        $till->na@from@me();"#,
        expect![[r#"
        (nothing offered)
    "#]],
    );
}

#[test]
fn what_is_already_caught_is_not_offered() {
    check(
        r#"        try {
            $till->op@from@en();
        } catch (\App\Failure\Broken $e) {
        }"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn half_a_statement_is_not_one() {
    check(
        r#"        $a = @from@$till->open();@to@ $b = 1;"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn two_statements_on_a_line_are_not_parted() {
    check(
        r#"        @from@$till->open();@to@ $till->name();"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_function_declared_there_is_declared_later() {
    check(
        r#"        @from@function helper() {}@to@"#,
        expect![[r#"
        (nothing offered)
    "#]],
    );
}

#[test]
fn a_handler_inside_a_handler_has_a_name_of_its_own() {
    check(
        r#"        try {
            $till->name();
        } catch (\Exception $e) {
            @from@$till->close();@to@
        }"#,
        expect![[r#"
            use App\Failure\Broken;
            use App\Till\Till;

            class Shop
            {
                public function day(Till $till): void
                {
                    try {
                        $till->name();
                    } catch (\Exception $e) {
                        try {
                            $till->close();
                        } catch (Broken $exception) {
                            throw $exception;
                        }
                    }
                }
            }
        "#]],
    );
}

#[test]
fn what_opens_a_file_stays_the_first_thing_in_it() {
    expect![[r#"
        (nothing offered)
    "#]]
    .assert_eq(&after(
        "\n//- /src/app.php\n<?php\n@from@declare(strict_types=1);@to@\n",
        TITLE,
        None,
    ));
}
