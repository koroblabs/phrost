//! A helper declared `object` whose body hands back a `new class { ... }`.
//!
//! A test writes its double without a mock library and builds it in a helper:
//! `private function guard(bool $allow): object { return new class($allow) implements Guard { public
//! bool $checked = false; ... }; }`, and then `$this->guard(true)->checked`. Declared `object`, so
//! `member-on-object` reported every member the double declares -- and taking the hint away only
//! moved the problem, because `@return object` says the same thing. `object` is the widest object
//! type PHP has, and the body's own class gives nothing up: the rule lowering already applies to
//! `return new Row()` under an `object` declaration, reached for the anonymous class too.

use expect_test::expect;

use super::diagnostics::check_asked_for;

const ASKED: &[&str] = &["member-on-object"];

#[test]
fn the_double_a_helper_builds_is_its_own_class() {
    check_asked_for(
        r#"
//- /src/app.php
<?php
namespace App;

interface Guard
{
    public function allows(): bool;
}

class GuardTest
{
    public function test(): void
    {
        echo $this->native(true)->checked;
        echo $this->documented(true)->checked;
        $this->native(true)->allows();
        echo $this->passed($this)->checked;
    }

    private function native(bool $allow): object
    {
        return new class($allow) implements Guard {
            public bool $checked = false;

            public function __construct(private bool $allow) {}

            public function allows(): bool
            {
                $this->checked = true;
                return $this->allow;
            }
        };
    }

    /**
     * @return object
     */
    private function documented(bool $allow)
    {
        return new class($allow) {
            public bool $checked = false;

            public function __construct(public bool $allow) {}
        };
    }

    private function passed(object $given): object
    {
        return $given;
    }
}
"#,
        ASKED,
        expect![[r#"
            16:36-16:43 warning [member-on-object] Nothing declares $checked on object, which names no class
        "#]],
    );
}
