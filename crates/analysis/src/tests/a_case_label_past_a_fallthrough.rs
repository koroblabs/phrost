//! Two things PHP's own evaluation order settles about a `switch (true)` that rewrites its subject.
//!
//! A `case` label is evaluated only while PHP looks for the arm to enter. Falling through from one
//! arm into the next skips the next label, so no body has run when any label is read -- and a write
//! in an arm reached the labels below it all the same, each of which then read what the arm wrote.
//!
//! And `$dsn[3] = '-'` on a string sets an offset of the string. On a parameter declared `mixed`,
//! past a guard that proved it a string, the write made it an array.

use expect_test::expect;

use super::diagnostics::check;

#[test]
fn a_label_reads_the_subject_and_an_offset_write_keeps_a_string() {
    check(
        r#"
//- /src/app.php
<?php

function is_string(mixed $value): bool
{
}

function str_starts_with(string $haystack, string $needle): bool
{
}

function strlen(string $string): int
{
}

class Handle
{
}

class Unsupported
{
    public function __construct(string $message)
    {
    }
}

class Gateway
{
    /** @return resource|object */
    private static function open(string $dsn): mixed
    {
        return new Handle();
    }

    public static function pick(object|string $target): string
    {
        switch (true) {
            case !\is_string($target):
                throw new Unsupported('unsupported');
            case str_starts_with($target, 'oci:'):
                $target[3] = '-';
                $target = self::open($target);
                // no break
            case str_starts_with($target, 'pg:'):
            case str_starts_with($target, 'my:'):
                return 'sql';
        }
        return 'none';
    }

    public static function offset(mixed $dsn): mixed
    {
        if (!\is_string($dsn)) {
            throw new Unsupported('unsupported');
        }
        $dsn[3] = '-';
        return self::open($dsn);
    }

    public static function body_after_the_fallthrough(object|string $target): int
    {
        switch (true) {
            case !\is_string($target):
                return 0;
            case str_starts_with($target, 'oci:'):
                $target = self::open($target);
                // no break
            case str_starts_with($target, 'pg:'):
                return strlen($target);
        }
        return 0;
    }
}
"#,
        expect![[r#"
            68:31-68:38 error [incompatible-argument] $string takes string, and this may be resource
        "#]],
    );
}
