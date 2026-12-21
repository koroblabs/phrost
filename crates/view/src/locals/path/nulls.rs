//! Whether a path's value can be null: what proves it cannot, which writes put a null in it, and
//! a null a declaration cannot hold.

use super::*;

impl IndexView<'_> {
    /// Whether the value this path names cannot be null, whatever the type it resolves to says.
    ///
    /// The one question a `mixed` cannot answer about itself. [`Self::union_of`] folds a `mixed`
    /// operand into the whole answer deliberately -- PHP has no spelling for `?mixed`, and
    /// `$row[$key] ?? NULL` is written constantly -- so `decode($text) ?? []` resolves to `mixed`
    /// and the operator's own guarantee goes with it. Read off the *path* instead, where both
    /// constructs that make the guarantee still say so:
    ///
    /// - `A ?? B` chooses `B` exactly when `A` was null, so the value is null only if `B` is;
    /// - the join over a slot's writes is null only where one of its operands is, and its operands
    ///   are every path control could have taken -- the writes, and the one that skipped them.
    ///
    /// Anything else is asked of its own type, which is the answer everywhere the vocabulary can
    /// hold it. A path with steps is asked that way too: what a step off a non-null value reaches
    /// is the step's business.
    pub(super) fn cannot_be_null(
        &self,
        offset: TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
        budget: u8,
    ) -> bool {
        let Some(budget) = budget.checked_sub(1) else {
            return false;
        };
        if path.steps.is_empty() {
            match &path.root {
                // `??` and `?:` alike: one tests for null and the other for anything falsy, and a
                // null is falsy, so both choose the operand after it exactly when the one before
                // was null.
                PathRoot::EitherOf {
                    operands,
                    unless: phrost_body::Unless::Null | phrost_body::Unless::Falsy,
                } => {
                    if let Some(last) = operands.last() {
                        return self.cannot_be_null(offset, hir, &last.value, budget);
                    }
                }
                PathRoot::MaybeWritten {
                    writes,
                    read,
                    before,
                    otherwise,
                } => {
                    let every_write = writes
                        .iter()
                        .all(|write| self.cannot_be_null(offset, hir, &write.value, budget));
                    let skipped = matches!(otherwise, phrost_body::Otherwise::Impossible)
                        || self
                            .resolve_path(*before, hir, read, budget)
                            .and_then(|held| self.otherwise(offset, hir, held, otherwise, budget))
                            .is_some_and(|held| self.states_non_null(hir, &held));
                    return every_write && skipped;
                }
                _ => {}
            }
        }

        self.resolve_path(offset, hir, path, budget)
            .is_some_and(|held| self.states_non_null(hir, &held))
    }

    /// Whether the value this path names may be a `NULL` written in it, whatever else it may be.
    ///
    /// The dual of [`Self::cannot_be_null`], for the value whose type nothing resolves:
    /// `$arf = $this->data['arf'] ?? NULL; return $arf;` out of a `: string` is a `TypeError` on
    /// the run the key is missing, and it was silent because the element of a bare `array` is not
    /// known and the union with it is therefore not built. The `NULL` is not a guess about that
    /// element -- the author wrote it -- so the path says what the type cannot.
    ///
    /// Through the constructs that pass a written value on unchanged: `??` and `?:` and a ternary,
    /// the join over a name's writes, and a local's own binding. Anything else -- a guard's
    /// narrowing root among them, which is what `if (!$arf) { throw ...; }` leaves -- is `false`,
    /// which is the side that reports nothing.
    pub(crate) fn writes_a_null(
        &self,
        offset: TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
        budget: u8,
    ) -> bool {
        let Some(budget) = budget.checked_sub(1) else {
            return false;
        };
        if path.names_null() {
            return true;
        }
        if !path.steps.is_empty() {
            return false;
        }
        match &path.root {
            // `A ?? B` and `A ?: B` replace a null `A` with `B`, so only the last operand's null
            // gets out -- `$a ?? $b` where `$a` fell back to `NULL` is `$b` exactly then. A
            // ternary hands either branch on as it is.
            PathRoot::EitherOf {
                operands,
                unless: phrost_body::Unless::Null | phrost_body::Unless::Falsy,
            } => operands
                .last()
                .is_some_and(|last| self.writes_a_null(last.at, hir, &last.value, budget)),
            PathRoot::EitherOf { operands, .. } => operands
                .iter()
                .any(|operand| self.writes_a_null(operand.at, hir, &operand.value, budget)),
            PathRoot::MaybeWritten {
                writes,
                read,
                before,
                otherwise,
            } => {
                // The path that skipped every write keeps what was there before -- but only a plain
                // `$x = NULL` is read through it. A fallback written in a condition may have been
                // tested by that very condition (`elseif (null === $ip = $cache[$h] ?? null)`), and
                // the arm that skipped the writes is then the one where it was not null; the guard
                // is invisible to a walk of the path, so the path is not asked.
                writes
                    .iter()
                    .filter(|write| !phrost_body::written_in_a_condition(hir, write.at))
                    .any(|write| self.writes_a_null(write.at, hir, &write.value, budget))
                    || (match otherwise {
                        phrost_body::Otherwise::Unproved => true,
                        // A loop over something that may be empty leaves the value from before it.
                        phrost_body::Otherwise::UnlessEmpty { iterated, at } => {
                            !self.never_empty(*at, hir, iterated, budget)
                        }
                        _ => false,
                    } && self.holds_a_written_null(*before, hir, read))
            }
            PathRoot::Local(name) => phrost_body::local_binding(
                hir,
                offset,
                name.as_str(),
                &|hir, expr| self.call_never_returns(offset, hir, expr),
                &self.asserting(),
            )
            .is_some_and(|bound| {
                let at = bound.written_at.unwrap_or(offset);
                self.writes_a_null(at, hir, &bound.value, budget)
            }),
            _ => false,
        }
    }

    /// Whether a local was last given the literal `NULL` itself -- `$best = NULL;` -- before `at`.
    pub(super) fn holds_a_written_null(
        &self,
        at: TextSize,
        hir: &FileHir,
        read: &phrost_body::ValuePath,
    ) -> bool {
        let (PathRoot::Local(name), []) = (&read.root, read.steps.as_slice()) else {
            return read.names_null();
        };
        phrost_body::local_binding(
            hir,
            at,
            name.as_str(),
            &|hir, expr| self.call_never_returns(at, hir, expr),
            &self.asserting(),
        )
        .is_some_and(|bound| bound.value.names_null())
    }

    /// Whether a type says the value is not null, rather than merely failing to say it is.
    ///
    /// `mixed` is the one type that answers `Impossible` to the null question without meaning it,
    /// and the answer is deliberate: it is what keeps a `mixed` silent everywhere it is passed on,
    /// because PHP has no `?mixed` to distinguish. Read as a *claim* it turns that silence into an
    /// assertion about another type -- `$this->shown = apply_filters($hook, $show);` into a
    /// `?bool` property would have had its null taken off by a call declared to return anything at
    /// all. So the one type that cannot make the claim is named here.
    pub(super) fn states_non_null(&self, hir: &FileHir, held: &Held) -> bool {
        self.kind_of_held(hir, held) != Some(phrost_model::BuiltinTy::Mixed)
            && self.null_reach_of(hir, held) == SentinelReach::Impossible
    }

    /// Whether an alternative is a guard's `is_null` on a value that cannot be null.
    ///
    /// Alone, such a guard is the answer -- it is about this position, the declaration about every
    /// one. Beside others it is an alternative that never held: `is_null($name) ||
    /// isset($config[$name])` on a string is the second one, and keeping the first put a null in a
    /// union of what the value may be.
    pub(super) fn null_that_cannot_hold(
        &self,
        hir: &FileHir,
        operand: &phrost_body::ValuePath,
        budget: u8,
    ) -> bool {
        let PathRoot::Null {
            of,
            at,
            strictly: true,
        } = &operand.root
        else {
            return false;
        };
        operand.steps.is_empty()
            && self.resolve_path(*at, hir, of, budget).is_some_and(|held| {
                self.null_reach_of(hir, &held) == crate::SentinelReach::Impossible
            })
    }
}
