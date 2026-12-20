//! `doc-var-omits-null`: a local's `@var` that leaves out a null the value may hold.
//!
//! Asked for, because taking the null off is usually why the tag was written. What it is there for
//! is the run where the assertion is wrong: a lookup that found nothing, annotated as the thing it
//! looks up, handed on to code that takes only that.

use expect_test::expect;

use super::diagnostics::check_asked_for;

#[test]
fn an_annotation_leaving_out_a_null_the_lookup_may_return_is_reported() {
    check_asked_for(
        r#"
//- /src/Tier.php
<?php
namespace App;

class Tier
{
    public function size(): int { return 0; }
}

final class GoldTier extends Tier {}

final class Ladder
{
    public function tierFor(int $points): ?Tier { return null; }

    /** @return Tier|null */
    public function first() { return null; }

    public function cap(int $points): int
    {
        /** @var GoldTier $tier */
        $tier = $this->tierFor($points);
        return $tier->size();
    }

    public function floor(): int
    {
        /** @var ?Tier $tier */
        $tier = $this->first();
        return $tier === null ? 0 : $tier->size();
    }

    public function said(): int
    {
        /** @var Tier|null $tier */
        $tier = $this->tierFor(1);
        /** @var mixed $anything */
        $anything = $this->tierFor(2);
        /** @var Tier $placeholder */
        $placeholder = null;
        return [$tier, $anything, $placeholder] === [] ? 1 : 0;
    }

    public function documented(): int
    {
        /** @var Tier $tier */
        $tier = $this->first();
        return $tier->size();
    }
}
"#,
        &["doc-var-omits-null"],
        expect![[r#"
            21:17-21:40 warning [doc-var-omits-null] @var GoldTier $tier leaves out the null this may be: ?Tier
            46:17-46:31 warning [doc-var-omits-null] @var Tier $tier leaves out the null this may be: ?Tier
        "#]],
    );
}
