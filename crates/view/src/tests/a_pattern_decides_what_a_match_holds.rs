//! What `preg_match($pattern, $subject, $matches)` leaves in `$matches`, read off the pattern.
//!
//! The declaration can only say `array<string>`: which keys are there is the pattern's business.
//! A written pattern says it exactly -- `[0]` and a key per group, named groups twice, the groups
//! after the last one every match fills optional -- and nothing at all when the call answered
//! `0`. So the variable is `array{}` or the match, and every way PHP code tests the call's answer
//! is a test of which.

use expect_test::expect;

use super::{Query, check_view};

const PCRE: &str = r#"
//- /stubs/pcre.php  stub
<?php
/**
 * @param-out array<string> $matches
 */
function preg_match(string $pattern, string $subject, &$matches = [], int $flags = 0, int $offset = 0): int|false {}
function count(\Countable|array $value, int $mode = 0): int {}
"#;

#[test]
fn the_groups_a_pattern_writes() {
    check_view(
        &[
            PCRE,
            r#"
//- /src/Tokens.php
<?php
namespace App;

class Tokens
{
    public function read(string $line, $flags): void
    {
        preg_match('/^(?<key>\w+)=(\d+)?(?:;(\w+))?$/', $line, $pair);
        $p@unchecked@air;
        preg_match('/^' . $line . '$/', $line, $built);
        $b@built@uilt;
        preg_match('/(a)(b)/', $line, $flagged, $flags);
        $f@flagged@lagged;
    }
}
"#,
        ]
        .concat(),
        &[
            Query::variable_type("named, optional at the end", "unchecked"),
            Query::variable_type("a pattern that is not written", "built"),
            Query::variable_type("flags nothing settles", "flagged"),
        ],
        expect![[r#"
            named, optional at the end
            - array{}|array{0: string, key: string, 1: string, 2?: string, 3?: string}
            a pattern that is not written
            - string[]
            flags nothing settles
            - string[]
        "#]],
    );
}

#[test]
fn every_way_the_answer_is_tested() {
    check_view(
        &[
            PCRE,
            r#"
//- /src/Lines.php
<?php
namespace App;

class Lines
{
    public function truthy(string $line): void
    {
        if (preg_match('/^(\d+)-(\d+)$/', $line, $range)) {
            $r@truthy@ange;
        }
    }

    public function leaves(string $line): void
    {
        if (!preg_match('/^(\d+)$/', $line, $digits)) {
            return;
        }
        $d@leaves@igits;
    }

    public function compared(string $line): void
    {
        if (preg_match('/^(\w+)$/', $line, $word) === 1) {
            $w@compared@ord;
        }
    }

    public function not_false(string $line): void
    {
        if (preg_match('/^(\w+)$/', $line, $maybe) !== false) {
            $m@not_false@aybe;
        }
    }

    public function flag(string $line): void
    {
        $found = (bool) preg_match('/^#(\w+)/', $line, $tag);
        if (!$found) {
            return;
        }
        $t@flag@ag;
    }

    public function compared_flag(string $line): void
    {
        $valid = preg_match('/^(<)(\/)?(\w+)$/', $line, $element);
        if (1 !== $valid) {
            return;
        }
        $e@compared_flag@lement;
    }

    public function initialised(string $line): void
    {
        $pair = [];
        if (!preg_match('/^(\w+)=(\w+)$/', $line, $pair)) {
            return;
        }
        $p@initialised@air;
    }

    public function emptied(string $line): void
    {
        preg_match('/^@(\w+)/', $line, $mention);
        if ($mention === []) {
            return;
        }
        $m@emptied@ention;
    }

    public function counted(string $line): void
    {
        preg_match('/^(\w+):(\w+)$/', $line, $parts);
        if (count($parts) !== 3) {
            return;
        }
        $p@counted@arts;
    }
}
"#,
        ]
        .concat(),
        &[
            Query::variable_type("inside the truthy branch", "truthy"),
            Query::variable_type("past a branch that leaves on no match", "leaves"),
            Query::variable_type("compared with one", "compared"),
            Query::variable_type("`!== false` admits no match", "not_false"),
            Query::variable_type("a cast flag", "flag"),
            Query::variable_type("a flag compared later", "compared_flag"),
            Query::variable_type("initialised before the guarded call", "initialised"),
            Query::variable_type("against the empty array", "emptied"),
            Query::variable_type("a count of three", "counted"),
        ],
        expect![[r#"
            inside the truthy branch
            - array{0: string, 1: string, 2: string}
            past a branch that leaves on no match
            - array{0: string, 1: string}
            compared with one
            - array{0: string, 1: string}
            `!== false` admits no match
            - array{}|array{0: string, 1: string}
            a cast flag
            - array{0: string, 1: string}
            a flag compared later
            - array{0: string, 1: string, 2: string, 3: string}
            initialised before the guarded call
            - array{0: string, 1: string, 2: string}
            against the empty array
            - array{0: string, 1: string}
            a count of three
            - array{0: string, 1: string, 2: string}
        "#]],
    );
}

#[test]
fn a_second_call_replaces_what_the_first_proved() {
    check_view(
        &[
            PCRE,
            r#"
//- /src/Keys.php
<?php
namespace App;

class Keys
{
    public function chain(string $key): void
    {
        if (preg_match('/^(\d+)$/', $key, $m)) {
            return;
        }
        if (preg_match('/^(\w+)-(\d+)$/', $key, $m)) {
            $m@second@;
        }
    }

    public function otherwise(string $key): void
    {
        if (preg_match('/^x$/', $key, $hit)) {
            return;
        } elseif (preg_match('/^(y)(z)$/', $key, $hit)) {
            $h@otherwise@it;
        }
    }

    public function itself(?string $pattern): void
    {
        preg_match('/^./u', $pat@argument@tern, $pattern);
    }
}
"#,
        ]
        .concat(),
        &[
            Query::variable_type("the second call's match", "second"),
            Query::variable_type("an elseif's own call", "otherwise"),
            Query::variable_type("an argument is read before the call writes", "argument"),
        ],
        expect![[r#"
            the second call's match
            - array{0: string, 1: string, 2: string}
            an elseif's own call
            - array{0: string, 1: string, 2: string}
            an argument is read before the call writes
            - ?string
        "#]],
    );
}
