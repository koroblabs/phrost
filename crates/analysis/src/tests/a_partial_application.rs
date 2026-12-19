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
