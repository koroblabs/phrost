//! A disjunction whose last operand rebinds the value it is about.
//!
//! `if ($feed->ready || $feed = self::upstream($feed))` is how a fallback is written in one line:
//! either the first operand held and the value is what it was, or it failed, the assignment ran,
//! and the branch only runs because what it wrote is truthy. Neither operand proves anything alone,
//! so the guard read as nothing and the `?self` the fallback returns was a possible null in the
//! branch that cannot see one. The same shape as a guard that leaves is `!A && !($x = ...)`.
//!
//! The control is the one where the value before the guard could itself be null: the first operand
//! holding says nothing about it, and the report there is right.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn the_branch_holds_what_was_kept_or_what_the_fallback_wrote() {
    check(
        r#"
//- /src/app.php
<?php

class Feed
{
    public bool $ready = false;
    public int $cursor = 0;

    private static function upstream(self $feed): ?self
    {
        return null;
    }

    public function branch(Feed $feed): int
    {
        if ($feed->ready || $feed = self::upstream($feed)) {
            return $feed->cursor;
        }
        return 0;
    }

    public function leaving(Feed $feed): int
    {
        if (!$feed->ready && !$feed = self::upstream($feed)) {
            return 0;
        }
        return $feed->cursor;
    }

    public function kept_may_be_null(?Feed $feed, bool $flag): int
    {
        if ($flag || $feed = self::upstream($this)) {
            return $feed->cursor;
        }
        return 0;
    }
}
"#,
        expect![[r#"
            32:20-32:25 warning [possibly-null-receiver] Cannot access property $cursor on ?Feed
        "#]],
    );
}
