//! Replacing a `@param array` on a private method with what every caller in its class passes.
//!
//! The whole file after the edit, for the reason `a_return_that_says_only_array` gives. Each
//! negative is one way the callers stop being evidence: two of them disagree, one is a value
//! nothing describes, the method is handed on as a callable, or it is not private.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::{ActionKind, code_actions};

/// Every refactor's title and the file with the first parameter refinement applied.
fn check(fixture: &str, marker: &str, expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let mut world = World::build(&spec);
    world.set_house_style("drupal");
    let world = world;
    let position = spec.markers().position(marker);
    let file = world.file_id(&position.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[ActionKind::Refactor],
            asked: Default::default(),
            other_files: None,
        };
        let Some(action) = code_actions(&request)
            .into_iter()
            .find(|action| action.title.starts_with("Say what callers pass"))
        else {
            return "(nothing offered)\n".to_owned();
        };
        let mut text = format!("{}\n", action.title);
        let mut body = world.text_of(file).to_string();
        let mut edits = action.edits.clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        for edit in edits {
            let range = usize::from(edit.range.start())..usize::from(edit.range.end());
            body.replace_range(range, &edit.text);
        }
        text.push_str(&body);
        text
    });

    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}

#[test]
fn every_caller_passing_one_shape_writes_it() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    public function open(int $id): string
    {
        return $this->label(['id' => $id, 'name' => 'cash']);
    }

    public function close(int $id, string $name): string
    {
        return self::label(['id' => $id + 1, 'name' => $name]);
    }

    /**
     * Builds a label.
     *
     * @param array $entry
     *   The entry.
     */
    private function la@here@bel(array $entry): string
    {
        return $entry['name'];
    }
}
"#,
        "here",
        expect![[r#"
            Say what callers pass for $entry
            <?php
            namespace App;

            final class Ledger
            {
                public function open(int $id): string
                {
                    return $this->label(['id' => $id, 'name' => 'cash']);
                }

                public function close(int $id, string $name): string
                {
                    return self::label(['id' => $id + 1, 'name' => $name]);
                }

                /**
                 * Builds a label.
                 *
                 * @param array{id: int, name: string} $entry
                 *   The entry.
                 */
                private function label(array $entry): string
                {
                    return $entry['name'];
                }
            }
        "#]],
    );
}

#[test]
fn a_recursive_call_handing_it_on_and_an_omitted_default_agree() {
    check(
        r#"
//- /src/Tree.php
<?php
namespace App;

final class Tree
{
    public function all(): int
    {
        return $this->count([1, 2, 3]) + $this->count();
    }

    /**
     * @param array $sizes
     */
    private function co@here@unt(array $sizes = [], int $depth = 0): int
    {
        if ($depth > 3) {
            return $this->count($sizes, $depth + 1);
        }
        return count($sizes);
    }
}
"#,
        "here",
        expect![[r#"
            Say what callers pass for $sizes
            <?php
            namespace App;

            final class Tree
            {
                public function all(): int
                {
                    return $this->count([1, 2, 3]) + $this->count();
                }

                /**
                 * @param int[] $sizes
                 */
                private function count(array $sizes = [], int $depth = 0): int
                {
                    if ($depth > 3) {
                        return $this->count($sizes, $depth + 1);
                    }
                    return count($sizes);
                }
            }
        "#]],
    );
}

#[test]
fn callers_that_disagree_leave_the_word() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    public function open(int $id): string
    {
        return $this->label(['id' => $id]) . $this->label(['name' => 'cash']);
    }

    /** @param array $entry */
    private function la@here@bel(array $entry): string
    {
        return '';
    }
}
"#,
        "here",
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_caller_passing_what_nothing_describes_leaves_the_word() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    public function open(array $raw): string
    {
        return $this->label(['id' => 1]) . $this->label($raw);
    }

    /** @param array $entry */
    private function la@here@bel(array $entry): string
    {
        return '';
    }
}
"#,
        "here",
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_method_handed_on_as_a_callable_leaves_the_word() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    public function open(array $rows): array
    {
        $this->label(['id' => 1]);
        return array_map([$this, 'label'], $rows);
    }

    /** @param array $entry */
    private function la@here@bel(array $entry): string
    {
        return '';
    }
}
"#,
        "here",
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_protected_method_leaves_the_word() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

class Ledger
{
    public function open(): string
    {
        return $this->label(['id' => 1]);
    }

    /** @param array $entry */
    protected function la@here@bel(array $entry): string
    {
        return '';
    }
}
"#,
        "here",
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_shape_lacking_a_key_the_body_reads_leaves_the_word() {
    check(
        r#"
//- /src/Ledger.php
<?php
namespace App;

final class Ledger
{
    /** @param array{id?: int} $input */
    public function open(array $input): string
    {
        return $this->label($input);
    }

    /** @param array $entry */
    private function la@here@bel(array $entry): string
    {
        return (string) ($entry['name'] ?? '');
    }
}
"#,
        "here",
        expect![[r#"
            (nothing offered)
        "#]],
    );
}
