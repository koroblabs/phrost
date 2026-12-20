//! A literal is the value it spells until something changes it, and every one of these is a way
//! code changes a value that a reader of the *visible* writes missed. Each was invisible while a
//! literal was a bare `int` or `non-falsy-string`, and each became a strict comparison reported as
//! always false once the literal was its value. Asked through `impossible-comparison`, whose message
//! renders what the subject is, and each fixture keeps one comparison that *is* settled, so an
//! empty answer cannot pass for a check that never ran.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn a_step_a_counter_takes_is_a_write() {
    // `$n++`, `++$m` and a loop's counter, read above and below the step. The last comparison is
    // the control: nothing steps `$fresh`.
    check_asked_for(
        r#"
//- /src/Retry.php
<?php
declare(strict_types=1);
namespace App;

final class Retry
{
    /** @param list<string> $jobs */
    public function run(array $jobs): bool
    {
        $n = 0;
        $n++;
        $m = 0;
        ++$m;
        $tries = 0;
        foreach ($jobs as $job) {
            if ($tries === 2) {
                echo $job;
            }
            $tries++;
        }
        $fresh = 0;
        return $n === 1 || $m === 1 || $tries === 3 || $fresh === 1;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            22:56-22:68 warning [impossible-comparison] this is always false: the value is 0 here, and never 1
        "#]],
    );
}

#[test]
fn a_name_a_closure_took_by_reference_is_written_by_every_call() {
    // `++$seen` and `$log .= ...` inside a closure that captured them: neither the closure's own
    // read nor the one after a call is the value they started with.
    check_asked_for(
        r#"
//- /src/Tally.php
<?php
declare(strict_types=1);
namespace App;

final class Tally
{
    public function run(): bool
    {
        $seen = 0;
        $log = '';
        $count = function (string $line) use (&$seen, &$log): bool {
            ++$seen;
            $log .= $line;
            return $seen === 1;
        };
        $count('a');
        $still = 'idle';
        return $seen === 2 || $log === 'a' || $still === 'busy';
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            18:47-18:64 warning [impossible-comparison] this is always false: the value is 'idle' here, and never 'busy'
        "#]],
    );
}

#[test]
fn a_loop_brings_round_what_an_earlier_arm_wrote() {
    // A state machine: the `elseif` reads what the `if` wrote on the pass before, a branch ending
    // in `continue` hands its write to the next pass, and a toggle reads its own last value. The
    // control is a state no arm ever writes.
    check_asked_for(
        r#"
//- /src/Lexer.php
<?php
declare(strict_types=1);
namespace App;

final class Lexer
{
    /** @param list<string> $lines */
    public function run(array $lines): int
    {
        $state = 'start';
        $last = null;
        $stripe = '';
        $hits = 0;
        foreach ($lines as $line) {
            $stripe = ('odd' === $stripe) ? '' : 'odd';
            if ($line === '#') {
                $state = 'comment';
            } elseif ($state === 'comment' || $last === 'sep') {
                $hits++;
            } elseif ($line === ',') {
                $last = 'sep';
                continue;
            }
            if ($state === 'closed') {
                $hits--;
            }
        }
        return $hits;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            24:17-24:36 warning [impossible-comparison] this is always false: the value is 'comment'|'start' here, and never 'closed'
        "#]],
    );
}

#[test]
fn a_static_variable_holds_what_the_last_call_left() {
    // `static $calls = 0;` is the value of the first call only. The control is a plain local.
    check_asked_for(
        r#"
//- /src/Once.php
<?php
declare(strict_types=1);
namespace App;

final class Once
{
    public function hit(): bool
    {
        static $calls = 0;
        $calls++;
        $plain = 0;
        return $calls === 1 || $plain === 1;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            12:32-12:44 warning [impossible-comparison] this is always false: the value is 0 here, and never 1
        "#]],
    );
}

#[test]
fn an_array_grown_by_a_union_holds_more_than_its_literal() {
    // `+=` and `= $a + [...]` both put elements in that no slot write shows. The control is an
    // element of the literal nothing grew.
    check_asked_for(
        r#"
//- /src/Options.php
<?php
declare(strict_types=1);
namespace App;

final class Options
{
    /** @param array<string, string> $extra */
    public function run(array $extra): bool
    {
        $grown = ['mode' => 'fast'];
        $grown += $extra;
        $joined = ['mode' => 'fast'];
        $joined = $joined + $extra;
        $kept = ['mode' => 'fast'];
        foreach ($grown as $one) {
            foreach ($joined as $two) {
                foreach ($kept as $three) {
                    return $one === 'slow' || $two === 'slow' || $three === 'slow';
                }
            }
        }
        return false;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            18:66-18:83 warning [impossible-comparison] this is always false: the value is 'fast' here, and never 'slow'
        "#]],
    );
}

#[test]
fn a_property_a_method_of_this_class_writes_is_not_what_was_written_before_the_call() {
    // `advance()` writes `$cursor` and `rewind()` writes it through a second call; `peek()` writes
    // nothing, so the value written before it is the control.
    check_asked_for(
        r#"
//- /src/Reader.php
<?php
declare(strict_types=1);
namespace App;

final class Reader
{
    private string $cursor = '';
    private string $mode = '';
    /** @var list<string> */
    private array $rows = [];

    public function read(): bool
    {
        $this->cursor = '';
        $this->mode = 'text';
        $this->advance();
        $first = $this->cursor === 'end';
        $this->cursor = '';
        $this->rewind();
        $second = $this->cursor === 'end';
        $this->peek();
        return $first || $second || $this->mode === 'binary';
    }

    private function advance(): void
    {
        $this->cursor = $this->rows[0] ?? 'end';
    }

    private function rewind(): void
    {
        $this->advance();
    }

    private function peek(): ?string
    {
        return $this->rows[0] ?? null;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            22:37-22:61 warning [impossible-comparison] this is always false: the value is 'text' here, and never 'binary'
        "#]],
    );
}

#[test]
fn an_element_read_by_a_computed_key_is_any_of_what_was_written() {
    // The last write into some slot is one of the values an element holds, not all of them; and
    // a write in the arm beside the read comes round the loop. The control reads a key the code
    // names.
    check_asked_for(
        r#"
//- /src/Parens.php
<?php
declare(strict_types=1);
namespace App;

final class Parens
{
    /** @param list<string> $tokens */
    public function run(array $tokens, int $at): bool
    {
        $stack = [];
        $named = ['top' => 'open'];
        foreach ($tokens as $token) {
            switch ($token) {
                case '(':
                    $stack[] = $token;
                    break;
                case ')':
                    if ('(' !== $stack[$at]) {
                        return false;
                    }
                    $stack[$at] = 'done';
                    break;
            }
        }
        return $named['top'] === 'shut';
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            25:16-25:40 warning [impossible-comparison] this is always false: the value is 'open' here, and never 'shut'
        "#]],
    );
}

#[test]
fn a_value_lowering_wrote_out_and_two_values_side_by_side() {
    // Two literals compared are the author's own question -- a platform check, a test's false --
    // and are not reported. A literal past 32 bits is still a value. A written-to offset makes a
    // string another string.
    check_asked_for(
        r#"
//- /src/Platform.php
<?php
declare(strict_types=1);
namespace App;

final class Platform
{
    public function run(string $c): bool
    {
        $mask = 'xx';
        $mask[0] = $c;
        $big = 3000000000;
        return 4000000000 === 2147483647 || $mask === 'xx' || $big === 5;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            12:63-12:73 warning [impossible-comparison] this is always false: the value is 3000000000 here, and never 5
        "#]],
    );
}

#[test]
fn a_docblock_that_says_template_in_its_prose_declares_none() {
    // `@return mixed` beside `@param mixed $fallback` is not a template bound by the argument,
    // whatever the description says -- so the call is not the value it was handed. The control is
    // a declared template, whose call is.
    check_asked_for(
        r#"
//- /src/Settings.php
<?php
declare(strict_types=1);
namespace App;

/**
 * Reads a setting, falling back to the template default when it is missing.
 *
 * @param string $name
 * @param mixed  $fallback
 * @return mixed
 */
function setting($name, $fallback = false)
{
    return $GLOBALS['settings'][$name] ?? $fallback;
}

/**
 * @template T
 * @param T $value
 * @return T
 */
function same($value)
{
    return $value;
}

final class Settings
{
    public function run(): bool
    {
        return setting('width', 1) === 2 || same(1) === 2;
    }
}
"#,
        &["impossible-comparison"],
        expect![[r#"
            31:45-31:58 warning [impossible-comparison] this is always false: the value is 1 here, and never 2
        "#]],
    );
}
