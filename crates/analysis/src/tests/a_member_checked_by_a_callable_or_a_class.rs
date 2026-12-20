//! Three spellings of "this method may be there" that are not `method_exists($x, 'm')` on the
//! receiver itself.
//!
//! `is_callable([$this->loader, 'reset'])` asks the question with the pair a call would make, and
//! answers it for a method the call can reach. `method_exists(Ticket::class, 'channel')` asks it of
//! a class named by its string, which vouches for a receiver of that class -- a library written
//! against two versions of a dependency checks the class once and calls through an instance. And
//! `method_exists($this, 'stubFor') ? self::stubFor(...)` asks it of the object a `self::` call
//! goes through. Each is a guard written on purpose, and each read as an undefined method.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_callable_pair_a_class_string_and_this_vouch_for_the_call() {
    check(
        r#"
//- /src/app.php
<?php

interface Loader
{
}

class Ticket
{
}

class Receipt
{
}

function method_exists(object|string $object_or_class, string $method): bool
{
}

function is_callable(mixed $value, bool $syntax_only = false): bool
{
}

class Desk
{
    public function __construct(private Loader $loader)
    {
    }

    public function pair(): void
    {
        if (is_callable([$this->loader, 'reset'])) {
            $this->loader->reset();
        }
    }

    public function by_class(Ticket $ticket): string
    {
        if (method_exists(Ticket::class, 'channel')) {
            return $ticket->channel();
        }
        return '';
    }

    public function through_this(): mixed
    {
        return method_exists($this, 'stubFor') ? self::stubFor('x') : null;
    }

    public function other_class(Receipt $receipt): string
    {
        if (method_exists(Ticket::class, 'channel')) {
            return $receipt->channel();
        }
        return '';
    }
}
"#,
        expect![[r#"
            52:30-52:37 error [undefined-method] Undefined method Receipt::channel()
        "#]],
    );
}
