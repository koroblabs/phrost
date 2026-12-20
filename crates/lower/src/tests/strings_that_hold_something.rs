//! What a string is known to hold, kept through lowering: the docblock refinements, and what a
//! string the source builds says by its own syntax.
//!
//! `non-empty-string` and `non-falsy-string` folded into `string` here, which left nothing for any
//! reader to know -- a parameter declaring one took a `''` without a word. Kept as builtins of their
//! own, and the forms that say more read as the non-empty one, the weaker claim that stays true.
//! `numeric-string` is deliberately not among them: see the lowering for why.

use expect_test::expect;

use super::{check_bodies, check_hir};

#[test]
fn a_docblock_refinement_of_string_is_kept() {
    check_hir(
        r#"
//- /src/Names.php
<?php
/**
 * @property non-empty-string $nonEmpty
 * @property non-falsy-string $nonFalsy
 * @property truthy-string $truthy
 * @property non-empty-lowercase-string $lowered
 * @property numeric-string $numeric
 * @property lowercase-string $lowercase
 * @property 'draft'|'sent' $status
 * @property '' $empty
 * @property '0' $zero
 * @property class-string $class
 */
class Names {}
"#,
        expect![[r#"
            class Names @ 14:7-14:12  [doc]
              property $nonEmpty: non-empty-string  public @ 3:31-3:40
              property $nonFalsy: non-falsy-string  public @ 4:31-4:40
              property $truthy: non-falsy-string  public @ 5:28-5:35
              property $lowered: non-empty-string  public @ 6:41-6:49
              property $numeric: string  public @ 7:29-7:37
              property $lowercase: string  public @ 8:31-8:41
              property $status: 'draft'|'sent'  public @ 9:29-9:36
              property $empty: ''  public @ 10:17-10:23
              property $zero: '0'  public @ 11:18-11:23
              property $class: class-string  public @ 12:27-12:33
        "#]],
    );
}

/// Two facts about one string, written as an intersection, are the stronger fact.
///
/// Symfony's `Uid` writes `@phpstan-var non-empty-string&non-decimal-int-string`, which read as
/// `non-empty-string&string` once mago 1.61 knew the second word -- and an intersection is taken
/// apart by every reader, so `str_replace()` on it answered `string|array`. A class beside a string
/// is not a refinement of it and stays an intersection, as does `int` beside one.
#[test]
fn two_refinements_of_one_string_are_the_stronger() {
    check_hir(
        r#"
//- /src/Uid.php
<?php
/**
 * @property non-empty-string&non-decimal-int-string $canonic
 * @property non-falsy-string&non-empty-string $both
 * @property string&numeric-string&non-empty-string $three
 * @property non-empty-string&Stringable $withClass
 * @property non-empty-string&int $withInt
 */
class Uid {}
"#,
        expect![[r#"
            class Uid @ 9:7-9:10  [doc]
              property $canonic: non-empty-string  public @ 3:54-3:62
              property $both: non-falsy-string  public @ 4:48-4:53
              property $three: non-empty-string  public @ 5:53-5:59
              property $withClass: non-empty-string&Stringable  public @ 6:42-6:52
              property $withInt: non-empty-string&int  public @ 7:35-7:43
        "#]],
    );
}

#[test]
fn a_string_built_in_place_holds_what_its_written_text_does() {
    check_bodies(
        r#"
//- /src/Build.php
<?php
function build(string $s, int $i): void
{
    $a = $s . $s;
    $b = $s . '_id';
    $c = '0' . $s;
    $d = "{$s}";
    $e = "user:{$s}";
    $f = "0{$s}";
    $g = $s . $i;
    $s .= 'x';
    $s .= '';
}
"#,
        expect![[r#"
            <file scope>
              body @ 1:1-14:1
                ?? declaration (arrival) @ 2:1-13:2
            function build
              body @ 3:1-13:2
                assign @ 4:5-4:17
                  $a @ 4:5-4:7
                  =
                    operator -> string @ 4:10-4:17
                      $s @ 4:10-4:12
                      $s @ 4:15-4:17
                assign @ 5:5-5:20
                  $b @ 5:5-5:7
                  =
                    operator -> non-falsy-string @ 5:10-5:20
                      $s @ 5:10-5:12
                      string @ 5:15-5:20
                assign @ 6:5-6:18
                  $c @ 6:5-6:7
                  =
                    operator -> non-empty-string @ 6:10-6:18
                      string @ 6:10-6:13
                      $s @ 6:16-6:18
                assign @ 7:5-7:16
                  $d @ 7:5-7:7
                  =
                    operator -> string @ 7:10-7:16
                      $s @ 7:12-7:14
                assign @ 8:5-8:21
                  $e @ 8:5-8:7
                  =
                    operator -> non-falsy-string @ 8:10-8:21
                      $s @ 8:17-8:19
                assign @ 9:5-9:17
                  $f @ 9:5-9:7
                  =
                    operator -> non-empty-string @ 9:10-9:17
                      $s @ 9:13-9:15
                assign @ 10:5-10:17
                  $g @ 10:5-10:7
                  =
                    operator -> string @ 10:10-10:17
                      $s @ 10:10-10:12
                      $i @ 10:15-10:17
                compound assign @ 11:5-11:14
                  $s @ 11:5-11:7
                    string @ 11:11-11:14
                compound assign @ 12:5-12:13
                  $s @ 12:5-12:7
                    string @ 12:11-12:13
        "#]],
    );
}

/// A dependency is lowered declarations-only, and there a value written inside a shape's field is
/// folded into the refinement its text holds, while one written at the top of a parameter is kept.
/// The project's own code keeps both. An SDK that lists an enumeration in every field of ten
/// thousand request shapes otherwise makes each shape a type of its own.
#[test]
fn a_dependency_folds_the_values_inside_a_shape_and_keeps_the_rest() {
    let text = r#"<?php
/**
 * @property array{mode?: 'fast'|'slow', size: 1|2} $options
 * @property 'up'|'down' $direction
 */
class Request {}
"#;
    let mut interner = phrost_model::Interner::new();
    let render = |interner: &mut phrost_model::Interner, bodies: bool| {
        let file = phrost_model::FileId::from_raw(0);
        let attributes = crate::KeyedAttributes::default();
        let lowered = match bodies {
            true => crate::lower_text_with_bodies(interner, file, text, &attributes),
            false => crate::lower_text(interner, file, text, &attributes),
        };
        phrost_hir::render::render_file_hir(&lowered.hir, &phrost_model::LineIndex::new(text))
    };
    let dependency = render(&mut interner, false);
    let project = render(&mut interner, true);
    expect![[r#"
        class Request @ 6:7-6:14  [doc]
          property $options: array{mode?: non-falsy-string|non-falsy-string, size: int|int}  public @ 3:53-3:61
          property $direction: 'up'|'down'  public @ 4:26-4:36
        --
        class Request @ 6:7-6:14  [doc]
          property $options: array{mode?: 'fast'|'slow', size: 1|2}  public @ 3:53-3:61
          property $direction: 'up'|'down'  public @ 4:26-4:36
    "#]].assert_eq(&format!("{dependency}--\n{project}"));
}
