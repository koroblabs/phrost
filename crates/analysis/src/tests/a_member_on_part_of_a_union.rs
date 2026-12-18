//! A member one class of a union receiver declares and another does not, asked for as
//! `member-on-part-of-union`.
//!
//! `User|Guest $visitor` and then `$visitor->name()`: `User` writes it, `Guest` does not, and PHP
//! fails on every call a `Guest` arrives at -- PHPStan reports it from level 7. Off unless asked,
//! like `member-on-object`. Quiet where every class has the member, where the class that lacks it
//! answers unknown names through `__call`, where `method_exists` already asked, inside an
//! `isset`, and once a guard has told the classes apart.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for};

const FIXTURE: &str = r#"
//- /src/stubs.php
<?php
function method_exists(object|string $object_or_class, string $method): bool {}

//- /src/app.php
<?php
namespace App;

class User
{
    public string $email = '';
    public function id(): int { return 1; }
    public function name(): string { return ''; }
}

class Guest
{
    public function id(): int { return 0; }
}

class Proxy
{
    public function __call(string $name, array $arguments): mixed { return null; }
}

/** @return User|Guest */
function visitor(): object {}

function greet(User|Guest $visitor, User|Proxy $either): void
{
    $visitor->id();
    $visitor->name();
    echo $visitor->email;
    echo isset($visitor->email) ? 'set' : '';
    if (method_exists($visitor, 'name')) {
        $visitor->name();
    }
    if ($visitor instanceof User) {
        $visitor->name();
    }
    $either->name();
    visitor()->name();
}
"#;

const ASKED: &[&str] = &["member-on-part-of-union"];

#[test]
fn a_member_on_part_of_a_union_is_reported_when_asked_for() {
    check_asked_for(
        FIXTURE,
        ASKED,
        expect![[r#"
        27:15-27:19 warning [member-on-part-of-union] App\Guest has no method name(), and may be what arrives here
        28:20-28:25 warning [member-on-part-of-union] App\Guest has no property $email, and may be what arrives here
        37:16-37:20 warning [member-on-part-of-union] App\Guest has no method name(), and may be what arrives here
    "#]],
    );
}

#[test]
fn a_member_on_part_of_a_union_is_silent_unless_asked_for() {
    check(FIXTURE, expect![""]);
}
