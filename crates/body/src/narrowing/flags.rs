//! A condition written down once and tested later: a boolean local that holds a guard's result and
//! the writes that decide whether it still does.

use super::*;

/// Where to look for a boolean that was written down before it was tested.
///
/// `$isBulk = $app instanceof BulkOrderApplication;` and then, twenty lines later,
/// `if ($isBulk)`. A condition tested in several places gets written down once, and a report
/// generator is nothing but that shape -- one test at the top and a dozen uses below it.
#[derive(Clone, Copy)]
pub(crate) struct Flags<'a> {
    pub(crate) scope: &'a Scope,
    /// The guard's own position. An assignment after it has not run yet.
    pub(crate) at: TextSize,
    /// `$a = $b; $b = $a;` is not code anyone means, but it is text an editor sees mid-edit, and a
    /// language server that hangs on it is worse than one that gives up.
    pub(crate) budget: u8,
    /// Whether a called function promises something about an argument. See [`AssertsArguments`].
    ///
    /// Carried here rather than passed beside the other three, because the guard reader recurses
    /// through `&&`, `!`, a strict comparison against `false` and a flag written down earlier --
    /// and this is needed at the bottom of all four. Whatever `proved_about` already reaches is
    /// where it belongs.
    pub(crate) asserts: AssertsArguments<'a>,
}

/// One assignment of a flag: the value it wrote down, and where the assignment ends.
#[derive(Clone, Copy)]
pub(crate) struct FlagWrite {
    pub(crate) value: ExprId,
    pub(crate) end: TextSize,
}

/// What a flag's reach is judged by. `return`, `throw` and `exit` leave; a call declared `never`
/// is read as falling through, because this layer cannot tell and [`Flags`] does not carry the
/// reader's answer. Wrong only in the direction that drops a claim: a write in a branch that ends
/// in `fail()` counts as one that may have run, which costs a finding and never hides one.
const LEAVING_BY_SYNTAX: NeverReturns<'static> = &|_, _| false;

impl Flags<'_> {
    /// The assignment of a flag that decides what testing it at `positive` proves.
    ///
    /// From the body's write sites rather than a walk of its statements: this is asked for every
    /// guard evaluated at every position, and the walk was the largest cost left in a diagnostics
    /// publish once the reach walks had gone.
    ///
    /// Newest first through the writes that may reach the guard, back to the first that certainly
    /// does -- it replaced everything older. Judged by reach and not by position alone, which is
    /// what the latest-before-the-guard scan got wrong: `if ($c) { $a = $x; } else { $a = $item
    /// !== null; }` ends with the second write and tests true just as readily after the first, and
    /// reading the second proved a non-null the code never checked.
    ///
    /// A write of the literal that cannot test `positive` is passed over -- `$ok = false; if ($c)
    /// { $ok = $x instanceof T; }` tests true only where the second ran, which is how a flag is
    /// written conditionally. Any other second candidate holds a value no claim here was read
    /// from, so two of them prove nothing. Nor does a flag that may never have been written, at the
    /// polarity an unset name satisfies.
    pub(crate) fn written(self, hir: &FileHir, flag: &str, positive: bool) -> Option<FlagWrite> {
        let facts = crate::facts::BodyFacts::of(hir);
        let mut found = None;
        let mut certain = false;
        for site in facts
            .writes_rooted_at(self.scope.body(), flag)
            .rev()
            .filter(|site| site.range.end() <= self.at)
        {
            let Some(reach) = facts.reach_of(hir, site, self.at, LEAVING_BY_SYNTAX) else {
                continue;
            };
            // A compound write, or one through an element, leaves the flag holding something no
            // condition was read from.
            let ExprData::Assign { target, value, .. } = hir.expr(site.expr) else {
                return None;
            };
            if !matches!(hir.expr(*target), ExprData::Variable { name, .. } if name.as_str() == flag)
            {
                return None;
            }
            if !Self::never_tests(hir, *value, positive) {
                if found.is_some() {
                    return None;
                }
                found = Some(FlagWrite {
                    value: *value,
                    end: site.range.end(),
                });
            }
            if reach == crate::reach::Reach::Certain {
                certain = true;
                break;
            }
        }
        // Unwritten on some path, where the name is null and tests false.
        if !certain && !positive {
            return None;
        }
        found
    }

    /// Whether a flag holding `value` can never test `positive`: `false` and `null` are never true,
    /// and `true` is never false.
    fn never_tests(hir: &FileHir, value: ExprId, positive: bool) -> bool {
        match hir.expr(value) {
            ExprData::Literal { kind, .. } => match positive {
                true => matches!(kind, LiteralKind::False | LiteralKind::Null),
                false => matches!(kind, LiteralKind::True),
            },
            _ => false,
        }
    }

    /// Whether what `subject` names may have been replaced after a flag about it was written down.
    ///
    /// A flag keeps what its condition proved about the value the subject held *then*, while the
    /// claim is resolved where the flag is tested -- so `$ok = $item !== null; $item = $next;
    /// if ($ok)` proved `$next` not null. A write that only *may* have run counts as surely as one
    /// that did: what the subject holds at the guard is then the join of both, and the claim would
    /// narrow the half it was never about. A guard tests its subject where it stands and needs no
    /// such check; a flag is the one way a test outlives its subject.
    ///
    /// Assignments only, as for a guard. `??=` writes only where the value was null, which a claim
    /// that it is not null has already ruled out.
    pub(crate) fn rewritten(self, hir: &FileHir, subject: Subject<'_>, since: TextSize) -> bool {
        let facts = crate::facts::BodyFacts::of(hir);
        facts
            .writes_that_may_root_at(self.scope.body(), subject.written_root())
            .filter(|site| site.range.start() > since && site.range.end() <= self.at)
            .filter(|site| subject.may_be_written_by(site))
            .filter(|site| match hir.expr(site.expr) {
                ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. } => {
                    subject.replaced_by(hir, *target)
                }
                _ => false,
            })
            .any(|site| {
                facts
                    .reach_of(hir, site, self.at, LEAVING_BY_SYNTAX)
                    .is_some()
            })
    }

    /// Whether the function this name resolves to promises something about an argument.
    pub(crate) fn asserts(self, hir: &FileHir, name: phrost_hir::NameRefId) -> bool {
        self.asserts.asserts(hir, name)
    }

    /// Which argument a call asserts is `true` or `false`, and which. See
    /// [`crate::proved_memo::Asserts::condition_argument`].
    pub(crate) fn condition_argument(
        self,
        hir: &FileHir,
        call: phrost_hir::ExprId,
    ) -> Option<(usize, bool)> {
        self.asserts.condition_argument(hir, call)
    }

    /// Whether a method of this name may promise something about a member of its receiver.
    pub(crate) fn asserts_member(self, method: &str) -> bool {
        self.asserts.asserts_member(method)
    }

    pub(crate) fn spend(self) -> Option<Self> {
        (self.budget > 0).then_some(Self {
            budget: self.budget - 1,
            ..self
        })
    }
}

/// How many boolean flags to follow through. Two is one more than anyone writes.
pub(crate) const FLAG_DEPTH: u8 = 2;
