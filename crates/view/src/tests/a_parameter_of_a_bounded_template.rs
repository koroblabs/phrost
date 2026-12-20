//! A parameter a method's own template types is, inside the body, at least the template's class
//! bound -- and a call the contract cannot settle returns at least that much.
//!
//! `@template TRelated of Model` + `@param class-string<TRelated> $related` is how a factory takes
//! the class to build, and handing `$related` on to a helper documented the same way gave the helper's
//! `@return TRelated` nothing to read: the argument is a class-string of a template, not of a class.
//! Every access on what came back went unresolved. The bound is what PHPStan reads there. A call
//! that names its class still gets that class, not the bound.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_parameter_of_a_bounded_template() {
    check_view(
        r#"
//- /src/Hull.php
<?php
namespace Slip;

abstract class Hull
{
    public function keel(): string { return ''; }
}

final class Skiff extends Hull {}

//- /src/Yard.php
<?php
namespace Slip;

class Yard
{
    /**
     * @template THull of Hull
     * @param  class-string<THull>  $class
     * @return THull
     */
    protected function build($class) { return new $class; }

    /**
     * @template THull of Hull
     * @param  class-string<THull>  $kind
     * @param  THull  $given
     */
    public function launch($kind, $given): void
    {
        $m@made@ade = $this->build($kind);
        $g@given@iven = $given;
        $s@skiff@kiff = $this->build(Skiff::class);
    }
}
"#,
        &[
            Query::variable_type("a class-string of the caller's own template", "made"),
            Query::variable_type("a parameter typed by the template", "given"),
            Query::variable_type("a call naming its class", "skiff"),
        ],
        expect![[r#"
            a class-string of the caller's own template
            - Hull
            a parameter typed by the template
            - Hull
            a call naming its class
            - Skiff
        "#]],
    );
}
