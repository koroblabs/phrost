//! What a call asserted about a value, after a destructuring wrote the value again.
//!
//! `[, $events] = $next` replaces `$events` exactly as `$events = $next[1]` does, but the walk that
//! reads a call statement's `@phpstan-assert` asked whether the value was written since by reading
//! each assignment's target as a path, and a pattern is no path. So what a test asserted about the
//! first response's `$events[0]` outlived the second response and outranked the assertion made
//! about it: the element read as the class the previous response held. A guard was right already;
//! this was the second reader of the same rule.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn an_assertion_made_before_a_destructuring_write_does_not_outlive_it() {
    check(
        r#"
//- /src/Feed.php
<?php
namespace App;

interface Signal {}
final class Opened implements Signal { public function __construct(public int $lane) {} }
final class Payload implements Signal { public function __construct(public string $bytes) {} }

final class Feed
{
    /** @return array{0: int, 1: list<Opened|Payload>} */
    public function pull(string $raw): array { return [0, []]; }
}

final class Expect
{
    /**
     * @template T of object
     * @param class-string<T> $class
     * @phpstan-assert T $value
     */
    public static function kind(string $class, mixed $value): void {}
}

//- /src/Reader.php
<?php
namespace App;

final class Reader
{
    public function element(Feed $feed): string
    {
        [, $signals] = $feed->pull('a');
        Expect::kind(Opened::class, $signals[0]);
        echo $signals[0]->lane;

        [, $signals] = $feed->pull('b');
        Expect::kind(Payload::class, $signals[0]);
        return $signals[0]->bytes;
    }

    public function nested(Feed $feed): string
    {
        $one = $feed->pull('a')[1][0];
        Expect::kind(Opened::class, $one);
        [, [$one]] = $feed->pull('b');
        Expect::kind(Payload::class, $one);
        return $one->bytes;
    }

    public function control(Feed $feed): string
    {
        [, $signals] = $feed->pull('a');
        Expect::kind(Opened::class, $signals[0]);
        [$count] = $feed->pull('b');
        return $signals[0]->bytes . $count;
    }
}
"#,
        expect![[r#"
            31:29-31:34 error [undefined-property] Undefined property App\Opened::$bytes
        "#]],
    );
}
