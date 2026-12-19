//! A union that admits null keeps the null through a guard that did not rule it out.
//!
//! Two rules, found together because each hid the other. A negative kind test on a nullable union
//! took the union apart without its null -- `! is_string($this->body)` on a `string|iterable|null`
//! property read as `iterable`, and the `foreach` under it was not reported. And the path around a
//! write guarded by `null === $x || true === $x` stated only the second half of what failing that
//! guard proves, so the null came back -- which went unseen exactly as long as the first rule threw
//! every nullable union's null away regardless.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_nullable_union_keeps_its_null_until_a_guard_rules_it_out() {
    check_view(
        r#"
//- /src/Stream.php
<?php
namespace App;

final class Stream
{
    private string|iterable|null $body = null;

    /** @return string|bool|null */
    private function enqueued() { return null; }

    public function read(): void
    {
        $body = $this->body;
        if (!\is_string($body)) {
            $chunks = $body;
        }
        $value = $this->enqueued();
        if (true === $value) {
            return;
        }
        $kept = $value;
        $class = $this->enqueued();
        if (null === $class || true === $class) {
            $class = '';
        }
        $c@chunks@hunks;
        $k@kept@ept;
        $c@class@lass;
    }
}
"#,
        &[
            Query::variable_type("not a string", "chunks"),
            Query::variable_type("not true", "kept"),
            Query::variable_type("around a write guarded by both", "class"),
        ],
        expect![[r#"
            not a string
            - ?iterable
            not true
            - string|false|null
            around a write guarded by both
            - string|false
        "#]],
    );
}
