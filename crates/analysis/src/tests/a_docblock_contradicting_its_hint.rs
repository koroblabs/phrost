//! A docblock type the native hint rules out, and a parameter's docblock leaving out the null its
//! hint takes.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for};

const FIXTURE: &str = r#"
//- /src/app.php
<?php
final class Query {}

class Docs
{
    /**
     * @param string $ruledOut
     * @param string $omitsNull
     * @param int|string $overlaps
     * @param string|null $widens
     * @param array<int, Query> $each
     * @return bool
     */
    public function run(int $ruledOut, ?string $omitsNull, int $overlaps, string $widens, Query ...$each): Query
    {
        return new Query();
    }

    /** @return void */
    public function nothing(): void {}

    /** @return string */
    public function named(): void {}
}
"#;

#[test]
fn a_docblock_no_value_of_the_hint_fits_is_reported() {
    // Only where every alternative is refused: an overlap, a docblock adding null, a variadic's
    // array and `@return void` over `: void` are each true of something the hint takes.
    check(
        FIXTURE,
        expect![[r#"
            14:21-14:24 warning [doc-contradicts-hint] @return bool contradicts the native Query: no value is both
            14:29-14:38 warning [doc-contradicts-hint] @param string $ruledOut contradicts the native int: no value is both
            23:21-23:26 warning [doc-contradicts-hint] @return string contradicts the native void: no value is both
        "#]],
    );
}

#[test]
fn a_docblock_leaving_out_the_null_is_reported_when_asked_for() {
    check_asked_for(
        FIXTURE,
        &["doc-param-omits-null"],
        expect![[r#"
            14:21-14:24 warning [doc-contradicts-hint] @return bool contradicts the native Query: no value is both
            14:29-14:38 warning [doc-contradicts-hint] @param string $ruledOut contradicts the native int: no value is both
            14:48-14:58 warning [doc-param-omits-null] @param string $omitsNull leaves out the null the native ?string takes
            23:21-23:26 warning [doc-contradicts-hint] @return string contradicts the native void: no value is both
        "#]],
    );
}

/// `mixed` is what an interface writes when PHP has no syntax for the type -- PSR-3's
/// `log(mixed $level, ...)` -- and the docblock of an implementation narrowing it says which values
/// it takes, not that it forgot one. The `?string` beside it is the control: still reported.
#[test]
fn a_docblock_narrowing_mixed_leaves_out_no_null() {
    check_asked_for(
        r#"
//- /src/app.php
<?php
enum Level: int { case Info = 1; }

final class Log
{
    /**
     * @param Level|int $level
     * @param string $message
     */
    public function log(mixed $level, ?string $message): void {}
}
"#,
        &["doc-param-omits-null"],
        expect![[r#"
            10:47-10:55 warning [doc-param-omits-null] @param string $message leaves out the null the native ?string takes
        "#]],
    );
}
