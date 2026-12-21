//! `actions::switch_to_match`: a `switch` that only picks a value, written as `match`.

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
            .find(|action| action.title == "Convert to match")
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
fn returning_arms_become_a_returned_match() {
    check(
        r#"
//- /src/app.php
<?php
function pick(int $x): string {
    sw@at@itch ($x) {
        case 1:
        case -2:
            return 'a';
        case 3:
            return 'b';
        default:
            return 'c';
    }
}
"#,
        expect![[r#"
            <?php
            function pick(int $x): string {
                return match ($x) {
                    1, -2 => 'a',
                    3 => 'b',
                    default => 'c',
                };
            }
        "#]],
    );
}

#[test]
fn assigning_arms_become_an_assigned_match() {
    check(
        r#"
//- /src/app.php
<?php
function pick(string $x): void {
    switch ($x) {
        case 'a':
            $v = 1;
            break;
        default:
            $v = @at@2;
            break;
    }
}
"#,
        expect![[r#"
            <?php
            function pick(string $x): void {
                $v = match ($x) {
                    'a' => 1,
                    default => 2,
                };
            }
        "#]],
    );
}

#[test]
fn enum_cases_match_an_enum() {
    check(
        r#"
//- /src/app.php
<?php
enum Suit { case Hearts; case Spades; const RED = 1; }
function pick(Suit $x) {
    sw@at@itch ($x) {
        case Suit::Hearts:
            return 'a';
        default:
            return 'b';
    }
}
"#,
        expect![[r#"
            <?php
            enum Suit { case Hearts; case Spades; const RED = 1; }
            function pick(Suit $x) {
                return match ($x) {
                    Suit::Hearts => 'a',
                    default => 'b',
                };
            }
        "#]],
    );
}

#[test]
fn a_property_typed_by_its_declaration() {
    check(
        r#"
//- /src/app.php
<?php
class Card {
    public int $rank = 1;

    public function name(): string {
        sw@at@itch ($this->rank) {
            case 1:
                return 'ace';
            default:
                return 'other';
        }
    }
}
"#,
        expect![[r#"
            <?php
            class Card {
                public int $rank = 1;

                public function name(): string {
                    return match ($this->rank) {
                        1 => 'ace',
                        default => 'other',
                    };
                }
            }
        "#]],
    );
}

/// Two spaces a level, and a last arm with nothing below it to fall into.
#[test]
fn an_arm_is_as_far_in_as_the_case_was() {
    check(
        r#"
//- /app.php
<?php
function size(int $n): string {
  sw@at@itch ($n) {
    case 1:
      $size = 'one';
      break;

    default:
      $size = 'many';
  }
  return $size;
}
"#,
        expect![[r#"
            <?php
            function size(int $n): string {
              $size = match ($n) {
                1 => 'one',
                default => 'many',
              };
              return $size;
            }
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

/// A function holding `switch ($x)` over `arms`, after whatever `declarations` it needs.
fn refused_arms(declarations: &str, params: &str, arms: &str) {
    refused(&format!(
        "//- /src/app.php\n<?php\n{declarations}function pick({params}) {{\n    sw@at@itch ($x) {{\n{arms}\n    }}\n}}\n"
    ));
}

const RETURNS: &str = "case 1: return 'a'; default: return 'b';";
const SUIT: &str = "enum Suit { case Hearts; case Spades; const RED = 1; }\n";

#[test]
fn no_default_is_refused() {
    refused_arms("", "int $x", r#"case 1: return 'a';"#);
}

#[test]
fn a_default_before_a_case_is_refused() {
    refused_arms("", "int $x", r#"default: return 'b'; case 1: return 'a';"#);
}

#[test]
fn a_default_sharing_its_arm_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: return 'a'; case 2: default: return 'b';"#,
    );
}

#[test]
fn a_fallthrough_with_a_body_is_refused() {
    refused_arms("", "int $x", r#"case 1: $v = 1; default: $v = 2; break;"#);
}

#[test]
fn a_second_statement_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: echo 1; return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_bare_return_is_refused() {
    refused_arms("", "int $x", r#"case 1: return; default: return 'b';"#);
}

#[test]
fn mixed_shapes_are_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: $v = 1; break; default: return 'b';"#,
    );
}

#[test]
fn two_variables_are_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: $v = 1; break; default: $w = 2; break;"#,
    );
}

#[test]
fn a_compound_assignment_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: $v .= 'a'; break; default: $v = 'b'; break;"#,
    );
}

#[test]
fn a_property_target_is_refused() {
    refused_arms(
        "",
        "int $x, object $o",
        r#"case 1: $o->v = 1; break; default: $o->v = 2; break;"#,
    );
}

#[test]
fn a_reference_assignment_is_refused() {
    refused_arms(
        "",
        "int $x, int $y",
        r#"case 1: $v = &$y; break; default: $v = 2; break;"#,
    );
}

#[test]
fn a_break_out_of_two_levels_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: $v = 1; break 2; default: $v = 2; break;"#,
    );
}

#[test]
fn a_comment_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case 1: /* one */ return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_nullable_subject_is_refused() {
    refused_arms("", "?int $x", RETURNS);
}

#[test]
fn a_union_subject_is_refused() {
    refused_arms("", "int|string $x", RETURNS);
}

#[test]
fn an_unknown_subject_is_refused() {
    refused_arms("", "$x", RETURNS);
}

#[test]
fn a_docblock_typed_parameter_is_refused() {
    refused_arms("/** @param int $x */\n", "$x", RETURNS);
}

#[test]
fn a_bool_subject_is_refused() {
    refused_arms(
        "",
        "bool $x",
        r#"case true: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_label_of_another_kind_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case '1': return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_constant_label_is_refused() {
    refused_arms(
        "",
        "int $x",
        r#"case PHP_INT_MAX: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_numeric_string_label_is_refused() {
    refused_arms(
        "",
        "string $x",
        r#"case ' 1.5e3': return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_case_of_another_enum_is_refused() {
    refused_arms(
        "enum Suit { case Hearts; }\nenum Rank { case Ace; }\n",
        "Suit $x",
        r#"case Rank::Ace: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_constant_of_the_enum_is_refused() {
    refused_arms(
        SUIT,
        "Suit $x",
        r#"case Suit::RED: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_nullable_enum_is_refused() {
    refused_arms(
        SUIT,
        "?Suit $x",
        r#"case Suit::Hearts: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn an_enum_in_a_union_is_refused() {
    refused_arms(
        SUIT,
        "Suit|int $x",
        r#"case Suit::Hearts: return 'a'; default: return 'b';"#,
    );
}

#[test]
fn a_by_reference_function_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
function &pick(int $x) {
    sw@at@itch ($x) {
        case 1:
            return $x;
        default:
            return $x;
    }
}
"#,
    );
}

#[test]
fn a_by_reference_method_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
class Box {
    public int $x = 1;

    public function &pick() {
        sw@at@itch ($this->x) {
            case 1:
                return $this->x;
            default:
                return $this->x;
        }
    }
}
"#,
    );
}

#[test]
fn a_by_reference_closure_is_refused() {
    refused(
        r#"
//- /src/app.php
<?php
$f = function &(int $x) {
    sw@at@itch ($x) {
        case 1:
            return $x;
        default:
            return $x;
    }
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
function pick(int $x) {
    sw@at@itch ($x) {
        case 1:
            return 'a';
        default:
            return 'b';
    }
}
"#,
    );
}
