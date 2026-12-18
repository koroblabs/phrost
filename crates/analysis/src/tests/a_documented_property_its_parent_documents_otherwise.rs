//! A property whose `@var` is not the type the property it replaces documents.
//!
//! PHP checks invariance only for a native type, so a docblock is the parent's whole promise.
//! Widening it breaks every read through the parent and is reported; narrowing it breaks a write
//! through the parent and is asked for, as PHPStan's `reportMaybesInPropertyPhpDocTypes` is. Two
//! spellings of one type are one promise, a parent's private property is not the one replaced, and
//! a native type is PHP's to check.

use expect_test::expect;

use super::diagnostics::{check, check_asked_for};

const FIXTURE: &str = r#"
//- /src/app.php
<?php
namespace App;

interface ParentInterface {}
interface ChildInterface extends ParentInterface {}

class Base
{
    /** @var ChildInterface|null */
    public $widened = null;
    /** @var ParentInterface|null */
    public $narrowed = null;
    /** @var ChildInterface|null */
    public $matching = null;
    /** @var string[] */
    public $spelt = [];
    /** @var int */
    private $hidden = 0;
    /** @var int */
    public int $native = 0;
}

final class Child extends Base
{
    /** @var ParentInterface|null */
    public $widened = null;
    /** @var ChildInterface|null */
    public $narrowed = null;
    /** @var ChildInterface|null */
    public $matching = null;
    /** @var array<int, string> */
    public $spelt = [];
    /** @var string */
    private $hidden = '';
    /** @var positive-int */
    public int $native = 1;
}
"#;

#[test]
fn a_widened_doc_type_is_reported_and_a_narrowed_one_when_asked_for() {
    check_asked_for(
        FIXTURE,
        &["narrowed-doc-property"],
        expect![[r#"
        26:12-26:20 warning [widened-doc-property] $widened is documented as ?ParentInterface, which admits more than the ?ChildInterface that App\Base documents
        28:12-28:21 warning [narrowed-doc-property] $narrowed is documented as ?ChildInterface, narrower than the ?ParentInterface that App\Base documents, so a write through App\Base may store what this does not admit
    "#]],
    );
}

#[test]
fn a_narrowed_doc_type_is_silent_unless_asked_for() {
    check(
        FIXTURE,
        expect![[r#"
        26:12-26:20 warning [widened-doc-property] $widened is documented as ?ParentInterface, which admits more than the ?ChildInterface that App\Base documents
    "#]],
    );
}
