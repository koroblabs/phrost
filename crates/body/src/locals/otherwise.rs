//! A write that may not have happened, and what the path that skipped it proved instead.

use super::*;

impl Scope {
    /// The writes a branch may have made, beside the name to read for what it held if none did.
    ///
    /// `before` is where the outermost branch any of them is in begins, which is the last position
    /// at which none of this had happened. Outside the construct on purpose, not merely before the
    /// first write: inside it the branch's own guard is in effect, and
    /// `if (!isset($x)) { $x = new Formatter(); }` would answer that `$x` was null -- which is true
    /// only on the path that then wrote it, and is the opposite of what the join is asking. It also
    /// keeps the lookup terminating, since none of these writes can be found from there.
    ///
    /// Reported at the *last* write, because that is where a reader is pointed at what happened to
    /// the name -- the same position the single-assignment answer gives.
    ///
    /// `read` is what to ask for the value before the branches, and `subject` is the same thing as
    /// the guard machinery names it -- a bare local, or a slot reached through a path. One join for
    /// both, so a property filled in a guarded branch gets the local's answer rather than none.
    pub(crate) fn maybe_written(
        &self,
        hir: &FileHir,
        maybe: &[MaybeWrite<'_>],
        offset: TextSize,
        read: ValuePath,
        subject: Subject<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Option<(TextSize, ValuePath)> {
        // Only the latest construct's writes are operands, and everything written before it is left
        // to the lookup: two constructs are a *chain*, not one join, and flattening them threw away
        // whatever was written between the two.
        //
        // ```php
        // $found = NULL;
        // foreach ($items as $item) { if ($item instanceof Doc) { $found = $item; break; } }
        // if (!$found) { throw new RuntimeException('missing'); }
        // if ($this->flag) { $found = $this->make(); }
        // ```
        //
        // Read as one join, the value before *everything* is the `NULL`, and the guard that rules it
        // out sits between the two constructs where nothing looked -- so the null came back and the
        // answer was `Doc|Doc|null`. Read as a chain, the second construct joins what it wrote with
        // whatever the name held just before it, which is the first join with the guard applied.
        //
        // Terminating for the reason the position always did: the lookup happens strictly before the
        // writes it is asked about, so each step moves earlier.
        let since = maybe.iter().map(|write| write.since).max()?;
        // And a write a later one in the same branch replaced is no operand at all: whichever way
        // the construct went, what it wrote is gone by the read.
        let facts = BodyFacts::of(hir);
        let maybe = maybe
            .iter()
            .filter(|write| write.since == since)
            .filter(|write| {
                !maybe
                    .iter()
                    .any(|later| facts.overwrites(hir, self.body(), later.site, write.site, offset))
            })
            .cloned()
            .collect::<Vec<_>>();
        let maybe = maybe.as_slice();

        let mut writes = Vec::with_capacity(maybe.len());
        for write in maybe {
            let value = match write.into_element {
                true => ValuePath::of(crate::path::PathRoot::ElementWrittenInto {
                    of: Box::new(read.clone()),
                    at: write.at,
                }),
                false => destructured_value(hir, write.expr, &write.slot)?,
            };
            // A guard written between the assignment and the end of its branch describes the value
            // this operand contributes, because control left the branch past it: `$em =
            // $this->find(); if (!$em) { throw ...; }` hands the join what the guard left and not
            // what the call declares. Later than the write, which is what tells it apart from the
            // branch's own entry guard -- that one is about the value the assignment replaced.
            let value = match write
                .ends
                // A "never" of its own, so no memo: see `crate::proved_memo`.
                .and_then(|arm| {
                    self.narrowing_at_arm_end(
                        hir,
                        arm,
                        subject,
                        &|_, _| false,
                        &crate::proved_memo::WithoutMemo(asserts),
                    )
                }) {
                Some((at, narrowed)) if at > write.at => narrowed,
                _ => value,
            };
            writes.push(crate::path::WriteSite {
                value,
                at: write.at,
            });
        }
        let before = since;
        // Where the join *arrives*, which for a write carried round a loop is the loop's start and
        // not where it is written: what it holds got here through the back edge, so a guard written
        // between there and the read is later than it and is the more specific claim about the very
        // value being joined. Ranked off `write.at` instead, the join outranked every such guard and
        // `if ($best !== NULL) { $best->m(); }` inside the loop kept the null it had just ruled out.
        let at = maybe
            .iter()
            .map(|write| match write.carried {
                true => write.since,
                false => write.at,
            })
            .max()?;
        Some((
            at,
            ValuePath::of(PathRoot::MaybeWritten {
                writes,
                otherwise: self.otherwise(hir, maybe, subject, asserts),
                read: Box::new(read),
                before,
            }),
        ))
    }

    /// What the path that skipped every one of these writes is known to satisfy.
    ///
    /// The skipped path skipped all of them, so it satisfies what skipping *any* of them requires:
    /// a claim true of the wider set is true of the intersection. A write whose branch guard says
    /// nothing about this name is therefore not fatal -- it contributes nothing and the others still
    /// decide -- while two that say *different* things do end it, because this carries one claim and
    /// picking either would state more than the code did.
    ///
    /// The neutral reading is what a nested lazy fill needs:
    ///
    /// ```php
    /// if ($c) { $this->data = new Fmt(); }
    /// else { if (!isset($this->data)) { $this->data = new Fmt(); } }
    /// return $this->data;
    /// ```
    ///
    /// Skipping the first write means taking the other arm, which says nothing; skipping the second
    /// means `isset` was true, which is the whole answer. Read as needing agreement, the first
    /// write's silence made the join keep a null the `isset` had ruled out -- and said it was
    /// *certain*, because what the name held before the construct is what the leaving guard at the
    /// top of the method had proved it to be.
    /// The path round a `foreach` whose every finished pass ran the writes, as the question of
    /// whether its subject was empty -- see [`Otherwise::UnlessEmpty`].
    ///
    /// Only a `foreach`, which is the one loop whose running at all is a fact about a value; only
    /// where the loop is the outermost construct the writes are in, read from outside it; and only
    /// where no `break` or `continue` stands before a write anywhere in the body, since either can
    /// finish every pass without it -- counted however deep, and whichever loop it names.
    fn unless_empty(&self, hir: &FileHir, maybe: &[MaybeWrite<'_>]) -> Option<Otherwise> {
        if maybe.iter().any(|write| write.carried || !write.repeated) {
            return None;
        }
        let since = maybe.first()?.since;
        if maybe.iter().any(|write| write.since != since) {
            return None;
        }
        let mut found = None;
        crate::walk::visit_every_statement(
            hir,
            hir.body(self.body()).statements,
            &mut |hir, id| {
                if let StmtData::Foreach {
                    subject,
                    body,
                    range,
                    ..
                } = hir.stmt(id)
                    && range.start() == since
                {
                    found = Some((*subject, *body));
                }
            },
        );
        let (subject, body) = found?;
        let end = crate::walk::branch_range(hir, body)?.end();
        let facts = BodyFacts::of(hir);
        let returns = |_: &FileHir, _: ExprId| false;
        for write in maybe {
            if facts.reach_of(hir, write.site, end, &returns) != Some(crate::reach::Reach::Certain)
            {
                return None;
            }
        }
        let first = maybe.iter().map(|write| write.at).min()?;
        let mut leaves_a_pass = false;
        crate::walk::visit_every_statement(hir, body, &mut |hir, id| {
            let data = hir.stmt(id);
            // A write inside a `try` the body holds: a throw before it lands in the handler and the
            // pass finishes without it, which the reach of the write does not count.
            leaves_a_pass = leaves_a_pass
                || (matches!(data, StmtData::Try { .. })
                    && maybe
                        .iter()
                        .any(|write| data.range().contains_inclusive(write.at)))
                || (data.range().start() < first
                    && matches!(
                        data,
                        StmtData::Leave { .. }
                            | StmtData::Unmodelled {
                                passage: phrost_hir::body::Passage::Elsewhere,
                                ..
                            }
                    ));
        });
        if leaves_a_pass {
            return None;
        }
        Some(Otherwise::UnlessEmpty {
            iterated: Box::new(crate::path::path_of(hir, subject)?),
            at: hir.expr(subject).range().start(),
        })
    }

    pub(crate) fn otherwise(
        &self,
        hir: &FileHir,
        maybe: &[MaybeWrite<'_>],
        subject: Subject<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Otherwise {
        // Whether the path exists at all comes first: a construct whose every arm writes has none,
        // and asking what a guard proved about it would be reading a claim about nothing.
        let writes = maybe.iter().map(|write| write.expr).collect::<Vec<_>>();
        if let Some(since) = maybe.first().map(|write| write.since)
            && BodyFacts::of(hir).writes_fill_every_arm(
                hir,
                self.body(),
                &writes,
                since,
                maybe.iter().all(|write| write.same_pass),
            )
        {
            return Otherwise::Impossible;
        }

        // A loop write has a skipped path no guard inside the loop describes, and it arrives in two
        // spellings: `repeated` is the read standing *outside* a loop the write is in, where the
        // body may never have run, and `carried` is the read standing at the top of the body with
        // the write below it, where the first pass reaches it before any guard has been evaluated.
        // Both mean the value from before the loop gets through untouched, so the complement of an
        // inner guard is a claim about a path that is not the only one. Answered before the
        // agreement below rather than as one more disagreeing voice, because what it says is that
        // there is no claim to make and not that two claims differ.
        if maybe.iter().any(|write| write.repeated || write.carried) {
            return self.unless_empty(hir, maybe).unwrap_or(Otherwise::Unproved);
        }

        // Every way around the writes, where they are in a tree of `if`s -- see
        // `crate::skipped_paths`. The reading below, one guard per write, is what answers the rest.
        if let Some(otherwise) = self.otherwise_by_paths(hir, maybe, subject, asserts) {
            return otherwise;
        }

        let mut agreed: Option<Otherwise> = None;
        for write in maybe {
            let proved = match self.proved_leaving_the_other_arm(hir, write, subject, asserts) {
                Some(proved) => proved,
                None => self.proved_entering(hir, write, maybe, subject, asserts),
            };
            if proved == Otherwise::Unproved {
                continue;
            }
            agreed = Some(match agreed {
                None => proved,
                Some(had) if had == proved => had,
                // An assertion is a claim this vocabulary cannot compare against the others, and
                // the path that skipped every write satisfies all of them -- so where one of the
                // two *can* be stated it is kept, rather than the pair cancelling out. Symfony's
                // `SlidingWindowLimiter` is the shape: one arm replaces the value when it is not a
                // `SlidingWindow` and the next when `isExpired()` says so, and the class is the
                // half worth carrying.
                Some(had) if matches!(proved, Otherwise::Reread(_)) => had,
                Some(Otherwise::Reread(_)) => proved,
                // Two skipped paths that prove different things, which is what an `if`/`elseif`
                // chain normalising a union produces: each arm replaces a different alternative, so
                // the path around all of them is where the value already was one of the others.
                // Symfony's `FixedWindowLimiter` writes it -- `$window` is replaced when it is not a
                // `CalendarAlignedWindow` and, in the other arm, when it is not a `Window`. Neither
                // claim survives the other, and what both say is that the value was there, which is
                // the only part of the meet there is a spelling for.
                Some(had) => match had.rules_out_null() && proved.rules_out_null() {
                    true => Otherwise::NotNull {
                        refused: crate::path::Refused::NullOnly,
                    },
                    false => return Otherwise::Unproved,
                },
            });
        }
        agreed.unwrap_or(Otherwise::Unproved)
    }

    /// What the path that skipped a write proved on its way out, when that path is the other arm of
    /// the same `if`.
    ///
    /// Later than the condition's complement, and so the claim that holds where the two paths meet:
    ///
    /// ```php
    /// if (is_int($level)) { $level = LogLevel::from($level); }
    /// elseif (!$level instanceof LogLevel) { throw new InvalidArgumentException(); }
    /// ```
    ///
    /// Skipping the write means taking the `elseif`, and coming out of it means the value is a
    /// `LogLevel` -- where the complement says only that it is not an int, which of a `mixed` is
    /// nothing. Only a write written directly in an arm: one nested deeper has a skipped path inside
    /// its own arm too, which the other arm's exit says nothing about.
    pub(super) fn proved_leaving_the_other_arm(
        &self,
        hir: &FileHir,
        write: &MaybeWrite<'_>,
        subject: Subject<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Option<Otherwise> {
        let facts = BodyFacts::of(hir);
        let construct = facts.innermost_statement(hir, self.body(), write.since)?;
        let StmtData::If {
            then_branch,
            else_branch,
            ..
        } = hir.stmt(construct)
        else {
            return None;
        };
        if hir.stmt(construct).range().start() != write.since {
            return None;
        }
        let written_in = facts.innermost_statement(hir, self.body(), write.at)?;
        let other = if hir.stmt_list(*then_branch).contains(&written_in) {
            *else_branch
        } else if hir.stmt_list(*else_branch).contains(&written_in) {
            *then_branch
        } else {
            return None;
        };
        if hir.stmt_list(other).is_empty() {
            return None;
        }
        let proved = self.claim_through(
            hir,
            other,
            subject,
            &|_, _| false,
            &crate::proved_memo::WithoutMemo(asserts),
            crate::narrowing::PROVED_DEPTH,
        )?;
        let from = hir.stmt(construct).range().start();
        match Self::otherwise_of(proved, from) {
            Otherwise::Unproved => None,
            otherwise => Some(otherwise),
        }
    }

    /// What the guard that let control into a write's branch proved about the name there.
    ///
    /// Read as the *complement*: a branch entered because the name was null is skipped on the path
    /// where it was not. Asked of the guard machinery rather than of the condition's shape, because
    /// each of these has four or five spellings -- `!$x`, `$x === NULL`, `empty($x)`, `!isset($x)`,
    /// and each of them again as the left of an `&&` -- and they are already recognised in one
    /// place. Asked at the write, where the branch's own guard holds and nothing after it does.
    ///
    /// Without the `: never` question, for the reason [`crate::reach`] refuses it: answering it
    /// resolves a call at the whole follow limit, and this is on the path every lookup takes. What
    /// that costs is a guard whose branch ends in such a call, which is one spelling of a leaving
    /// guard this will not see.
    pub(super) fn proved_entering(
        &self,
        hir: &FileHir,
        write: &MaybeWrite<'_>,
        maybe: &[MaybeWrite<'_>],
        subject: Subject<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Otherwise {
        let (at, since) = (write.at, write.since);
        // The branch condition read at the *skipped* polarity, which is not the complement of what
        // entering proved -- see [`Scope::narrowing_skipping`], where the `||` that separates them
        // is written out. With the argument-assertion question, which this used to decline on the
        // grounds that a null, a class and a kind are the only shapes read below: they are not, and
        // `if (!is_wp_error($thing)) { $thing = new WP_Error(); }` is how a whole framework writes
        // the very construct this answers.
        let Some((ends, from, proved)) = self.narrowing_skipping(hir, at, subject, asserts) else {
            return Otherwise::Unproved;
        };
        // A guard that also holds where the value is *read* is not the write's branch guard, and its
        // complement is then a claim about a path that does not exist. `since` is the start of the
        // outermost branch the reader is not in, so a guard written before that encloses both:
        //
        // ```php
        // if (!is_array($terms)) {
        //     if (',' !== $comma) { $terms = str_replace($comma, ',', $terms); }
        //     trim($terms, ' ,');
        // }
        // ```
        //
        // Complementing `!is_array` here says the path that skipped the write held an array, which
        // is the one thing the branch both lines are in rules out. It was invisible while narrowing a
        // value to a kind it could not be left it alone, and became `$string takes string, and this
        // is string|array` the moment that started answering.
        if ends < since {
            return Otherwise::Unproved;
        }
        if self.other_arm_writes(hir, write, maybe, from) {
            return Otherwise::Unproved;
        }
        Self::otherwise_of(proved, from)
    }

    /// Whether the arm of `write`'s guard that was *not* taken is written by another of the writes
    /// on every way through it.
    ///
    /// The complement of a guard describes the path around a write only where that path is not
    /// itself written. `if (null === $n) { $n = 1; } elseif ($n > 9) { $n = 9; }` is the shape: the
    /// `elseif` says nothing about `$n` being null, so the claim for its write comes from the outer
    /// test -- whose complement, `null === $n`, is the first arm, and that arm wrote. Read as the
    /// path around both, it put a null into a value no path leaves null.
    ///
    /// *Every* way through, or the claim stands: the first write's complement is the `else`, and the
    /// `elseif` inside it can be skipped, so part of that arm is the path around both and what the
    /// complement says holds there. Which is the claim that answers -- the value was not null.
    ///
    /// `from` is where the guard's condition starts, which is how [`Scope::narrowing_skipping`]
    /// names the guard it read.
    pub(super) fn other_arm_writes(
        &self,
        hir: &FileHir,
        write: &MaybeWrite<'_>,
        maybe: &[MaybeWrite<'_>],
        from: TextSize,
    ) -> bool {
        let facts = BodyFacts::of(hir);
        let guarded_by = |guard: &crate::facts::Guard| {
            guard.against.is_none() && hir.expr(guard.condition).range().start() == from
        };
        let Some(taken) = facts
            .if_guards_at(self.body(), write.at)
            .filter(guarded_by)
            .map(|guard| guard.positive)
            .last()
        else {
            return false;
        };
        maybe
            .iter()
            .filter(|other| other.at != write.at)
            .any(|other| {
                facts
                    .if_guards_at(self.body(), other.at)
                    .filter(|guard| guarded_by(guard) && guard.positive != taken)
                    .any(|arm| {
                        facts.reach_of(hir, other.site, arm.over.end(), &|_, _| false)
                            == Some(crate::reach::Reach::Certain)
                    })
            })
    }

    /// A claim about the value, in the vocabulary the path around a write is described in.
    pub(crate) fn otherwise_of(proved: crate::narrowing::Proved, from: TextSize) -> Otherwise {
        // A claim about what another claim left -- see [`Otherwise::Reread`]. Stated as the outer
        // half alone, the inner half was lost.
        if proved.nests() {
            return Otherwise::Reread(Box::new(ValuePath::of(proved.root(from))));
        }
        match proved {
            crate::narrowing::Proved::NotNull { refused, .. } => Otherwise::NotNull { refused },
            // The key is the container's declaration's to read, so the path around a write keeps
            // the half this vocabulary has a word for.
            crate::narrowing::Proved::HoldsKey { .. } => Otherwise::NotNull {
                refused: crate::path::Refused::TheSentinels,
            },
            // Only the bare claim: what a needle holds is read off its text, which this vocabulary
            // does not carry.
            crate::narrowing::Proved::NotEmptyString { like: None, .. } => {
                Otherwise::NotEmptyString
            }
            crate::narrowing::Proved::NoneOfKinds { refused, kinds, .. } => {
                Otherwise::NoneOfKinds { refused, kinds }
            }
            // Which kind that is, is the container's declaration's to say, and the vocabulary of
            // the path around a write has no word for a claim that needs a second value.
            crate::narrowing::Proved::KeyOf { .. }
            | crate::narrowing::Proved::ElementOf { .. }
            | crate::narrowing::Proved::NotIdenticalTo { .. }
            | crate::narrowing::Proved::SlotIs { .. }
            | crate::narrowing::Proved::LooselyEqualTo { .. }
            | crate::narrowing::Proved::SentinelsRefusedBy { .. }
            | crate::narrowing::Proved::MemberKind { .. }
            // The kind is spelled in a literal the body cannot read.
            | crate::narrowing::Proved::TypeName { .. } => Otherwise::Unproved,
            // `if ($x !== null) { $x = ...; }`, `isset` and `!is_null` alike: the path around the
            // write is the one where the value was null. Stated as the kind, because that is the
            // spelling `rules_out_null` and the reader already know -- a strict null test and
            // `is_null` are one claim. Not a falsy test, whose path around holds `0` and `''` too.
            crate::narrowing::Proved::Null { strictly: true, .. } => Otherwise::OfKind {
                kind: phrost_model::BuiltinTy::Null,
                settled: true,
            },
            crate::narrowing::Proved::Class {
                class,
                names: false,
                ..
            } => Otherwise::OfClass(class),
            // An instance or a class name, and which one the path around held is the type's to say.
            crate::narrowing::Proved::Class { names: true, .. } => Otherwise::Unproved,
            crate::narrowing::Proved::NotClass {
                class,
                exactly: false,
                ..
            } => Otherwise::NotOfClass(class),
            // What extends the class is still possible there, and nothing here knows whether
            // anything does.
            crate::narrowing::Proved::NotClass { exactly: true, .. } => Otherwise::Unproved,
            crate::narrowing::Proved::Kind {
                kind,
                holds,
                settled,
                ..
            } => match holds {
                true => Otherwise::OfKind { kind, settled },
                false => Otherwise::NotOfKind(kind),
            },
            // What a docblock tag proves cannot be stated in this vocabulary, so the claim travels
            // as the path a reader standing in the branch that was not taken would have resolved.
            asserted @ (crate::narrowing::Proved::Asserted { .. }
            | crate::narrowing::Proved::AssertedArgument { .. }
            | crate::narrowing::Proved::AssertedMember { .. }) => {
                Otherwise::Reread(Box::new(ValuePath::of(asserted.root(from))))
            }
            _ => Otherwise::Unproved,
        }
    }
}
