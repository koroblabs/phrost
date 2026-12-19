//! PHP 8.6's partial application: `formatPair('id:', ?)` is a `Closure` taking what the
//! placeholders left open, so a call made on it is judged by those parameters -- the bound ones are
//! gone, and a parameter nothing mentions without `...` takes its default.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_call_on_a_partial_application_is_judged_by_the_parameters_it_left_open() {
    // One closure per slot kind; each is called once with the wrong type for the parameter it
    // left open first, and once correctly. `$id` is read where it is bound, so it is no unused
    // parameter.
    check(
        r#"
//- /src/app.php
<?php
declare(strict_types=1);

class Repo
{
    public function find(int $id, string $mode, string $suffix = '!'): string
    {
        return $mode . $id . $suffix;
    }

    public static function tag(string $name, int ...$sizes): string
    {
        return $name;
    }

    public function run(int $id): void
    {
        $byHole = $this->find($id, ?);
        $byHole(1);
        $byHole('a');

        $byName = $this->find(mode: 'm', id: ?);
        $byName('m');
        $byName(1);

        $byRest = self::tag('n', 1, ...);
        $byRest('x');
        $byRest(2, 3);

        $first = $this->find(...);
        $first(1, 'a');
    }
}
"#,
        expect![[r#"
            19:17-19:18 error [incompatible-argument] $mode takes string, and this is int
            23:17-23:20 error [incompatible-argument] $id takes int, and this is non-falsy-string
            27:17-27:20 error [incompatible-argument] $sizes takes int, and this is non-falsy-string
        "#]],
    );
}

#[test]
fn a_hole_in_a_variadics_place_is_one_argument_and_a_reference_is_bound_where_it_is_written() {
    // `tag('n', ?, ?)` takes exactly two `int`s, so the second is judged as one; and the `$m` a
    // by-reference parameter is bound to exists from the partial application on, as it would after
    // `use (&$m)`.
    check(
        r#"
//- /src/app.php
<?php
declare(strict_types=1);

function tag(string $name, int ...$sizes): string
{
    return $name;
}

function matches(string $pattern, string $subject, ?array &$found = null): int
{
    return 0;
}

function run(): void
{
    $two = tag('n', ?, ?);
    $two(1, 'x');

    $match = matches('/a/', ?, $m);
    $match('abc');
    echo $m === null ? 0 : 1;
}
"#,
        expect![[r#"
            17:13-17:16 error [incompatible-argument] $sizes takes int, and this is non-falsy-string
        "#]],
    );
}
