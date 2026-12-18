//! Keywords that refine a kind PHP already has lower to the kind they refine.
//!
//! mago 1.61 made four of them keywords: `non-empty-scalar`, `callable-array`, `callable-object` and
//! `decimal-int-string`. Before it each was a hyphenated class name nobody declares, which hover
//! rendered as written and nothing could check against; read as keywords and not lowered, they
//! became no type at all. WordPress writes `decimal-int-string` in nineteen files.

use expect_test::expect;

use super::check_hir;

#[test]
fn a_refined_keyword_is_the_kind_it_refines() {
    check_hir(
        r#"
//- /src/Refined.php
<?php
/**
 * @property non-empty-scalar $nonEmptyScalar
 * @property callable-array $callableArray
 * @property callable-object $callableObject
 * @property callable-string $callableString
 * @property decimal-int-string $decimal
 * @property non-decimal-int-string $nonDecimal
 */
class Refined {}
"#,
        expect![[r#"
            class Refined @ 10:7-10:14  [doc]
              property $nonEmptyScalar: int|float|string|bool  public @ 3:31-3:46
              property $callableArray: callable  public @ 4:29-4:43
              property $callableObject: callable  public @ 5:30-5:45
              property $callableString: callable  public @ 6:30-6:45
              property $decimal: string  public @ 7:33-7:41
              property $nonDecimal: string  public @ 8:37-8:48
        "#]],
    );
}

#[test]
fn every_kind_of_float_is_a_float() {
    // mago 1.66 made five more, for the floats PHP computes: `finite-float`, `infinite-float`, both
    // signed infinities and `nan-float`. Left out of lowering they were no type at all -- a
    // property written `finite-float` held nothing a check could read.
    check_hir(
        r#"
//- /src/Floats.php
<?php
/**
 * @property finite-float $finite
 * @property infinite-float $infinite
 * @property positive-infinite-float $up
 * @property negative-infinite-float $down
 * @property nan-float $nan
 */
class Floats {}
"#,
        expect![[r#"
            class Floats @ 9:7-9:13  [doc]
              property $finite: float  public @ 3:27-3:34
              property $infinite: float  public @ 4:29-4:38
              property $up: float  public @ 5:38-5:41
              property $down: float  public @ 6:38-6:43
              property $nan: float  public @ 7:24-7:28
        "#]],
    );
}
