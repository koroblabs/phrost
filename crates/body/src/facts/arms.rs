//! What the facts say about branches and passes: whether writes fill every arm, which arm a write
//! sits in, whether a loop was skipped, and how far a write reaches.

use super::*;

impl BodyFacts {
    /// Whether these writes fill every arm of the construct beginning at `since`, so that control
    /// reaching past it came through one of them.
    ///
    /// The join a conditional write makes has three parts -- the writes, what the name held before
    /// the construct, and what the guard that skipped them proved -- and the third and second are
    /// about a path that sometimes does not exist. `if ($c) { $x = a(); } else { $x = b(); }` writes
    /// on both, so the value after it is one of the two and never what it was before; a lazily built
    /// property written that way read as its declared `?T` and reported the line that uses it.
    ///
    /// Only an `if` with a non-empty `else`, and the ternary that is the same shape -- both push
    /// exactly two exclusive arms of one construct, and an arm that is empty or absent pushes none,
    /// which is what makes counting them the test. A `switch` needs its `default` read and a `match`
    /// its own totality rule; neither is answered here, so both decline.
    ///
    /// A write counts for an arm only when that arm is the *last* branch it is in: one nested a
    /// level deeper is conditional again inside it, and the arm as a whole then writes nothing
    /// sure.
    ///
    /// And an arm that leaves counts as filled, because no path out of it reaches anything after
    /// the construct. `elseif (!$attr = $param->getAttributes(X::class)[0] ?? null) { continue; }
    /// else { $attr = $attr->newInstance(); }` is the shape: the `else` is the only way past, so
    /// the value there is what it wrote -- and joining the arm that left put the reflection
    /// object back beside the instance. `break` and `continue` count only where the read is in the
    /// same pass of the loop, which `in_the_loop` says; read after the loop, a `continue` is one
    /// more way the value from before gets through.
    pub(crate) fn writes_fill_every_arm(
        &self,
        hir: &FileHir,
        body: BodyId,
        writes: &[ExprId],
        since: TextSize,
        in_the_loop: bool,
    ) -> bool {
        let arms = self.exclusive_arms(since);
        if arms.len() != 2 {
            return false;
        }
        let sites = self.body(body).map_or(&[][..], |facts| &facts.writes);
        // Without the `: never` question, for the reason `proved_entering` gives: an arm ending in
        // such a call is one this does not count as leaving, which is the side that joins more.
        let never: NeverReturns<'_> = &|_, _| false;
        arms.iter().all(|&arm| {
            let Node::Branch {
                range,
                leaves,
                escapes,
                ..
            } = &self.nodes[arm]
            else {
                return false;
            };
            let leaves = match in_the_loop {
                true => escapes.holds(hir, never),
                false => leaves.holds(hir, never),
            };
            leaves
                || sites.iter().any(|site| {
                    writes.contains(&site.expr)
                        && site.chain.last().is_some_and(|last| *last == arm)
                })
                // An arm that is nothing but another construct -- an `elseif`, or a block holding one
                // `if` -- is filled when that construct is. Only a whole arm: a construct beside
                // other statements is one of several things the arm does, and the last of them
                // decides.
                || (self.is_one_construct(*range)
                    && self.writes_fill_every_arm(hir, body, writes, range.start(), in_the_loop))
        })
    }

    /// Whether some exclusive construct spans exactly this range -- an arm that is one `if`.
    pub(super) fn is_one_construct(&self, range: TextRange) -> bool {
        self.exclusive_arms(range.start()).iter().any(|&arm| {
            matches!(&self.nodes[arm], Node::Branch { construct, .. } if *construct == range)
        })
    }

    /// Where the construct begins whose *condition* holds `at` -- inside it and in none of its arms.
    ///
    /// The innermost, because an `elseif` is an `if` inside the outer one's `else`, and it is the
    /// inner one whose arms decide what the write leaves behind.
    pub(crate) fn condition_of(&self, at: TextSize) -> Option<TextSize> {
        let mut found: Option<TextSize> = None;
        for node in &self.nodes {
            let Node::Branch {
                construct,
                exclusive: true,
                ..
            } = node
            else {
                continue;
            };
            if !construct.contains(at) || found.is_some_and(|start| start >= construct.start()) {
                continue;
            }
            let in_an_arm = self.nodes.iter().any(|other| {
                matches!(other, Node::Branch { construct: theirs, range, exclusive: true, .. }
                    if theirs == construct && range.contains_inclusive(at))
            });
            if !in_an_arm {
                found = Some(construct.start());
            }
        }
        found
    }

    /// The exclusive arms of the construct beginning here, which is two for an `if` with a non-empty
    /// `else` and for a full ternary, and fewer for everything this declines to answer for.
    ///
    /// A lookup, from an index built with the facts. It was a scan of every branch node in the file,
    /// and recursing into an arm's own construct with the scan in hand took `check` from 180 ms to
    /// 350-520 -- which is why [`Self::writes_fill_every_arm`] declined to until the arms were
    /// indexed by their start.
    pub(super) fn exclusive_arms(&self, since: TextSize) -> &[usize] {
        self.arms_by_start.get(&since).map_or(&[], Vec::as_slice)
    }

    /// How surely `site` ran before control reached `offset`, or `None` if it cannot have.
    ///
    /// The same decision `reach::reaching_branch` and `reach::record_branches` make on the way
    /// down, made here on the way up the write's own chain: outermost first, because
    /// [`Reach::inside`] keeps the outermost branch a position is not in.
    /// Where a write *below* the position runs from, when a loop brings control back to it.
    ///
    /// The one direction a position walk cannot see. `$lowest = NULL; foreach ($grades as $grade) {
    /// if ($lowest === NULL || $grade->min() < $lowest->min()) { $lowest = $grade; } }` reads
    /// `$lowest` above the only write that gives it a value, and on every pass but the first that
    /// write has run -- so answering from the writes above the cursor alone said the name was
    /// certainly null, and the guard beside it then had nothing left to narrow.
    ///
    /// Always [`Reach::Possible`], never certain: the first pass reaches the read with whatever the
    /// name held before the loop, and that value has to stay among the answers. The position handed
    /// back is the **loop's** start, which is where the reader looks for it.
    ///
    /// A `catch` shares the branch shape and is not a loop, which is why the flag is on the node
    /// rather than read off "does not rule its siblings out".
    pub(crate) fn carried_from(
        &self,
        hir: &FileHir,
        site: &WriteSite,
        offset: TextSize,
        never: NeverReturns<'_>,
    ) -> Option<TextSize> {
        // The write the position is *inside* as well: `$alt = 'b' === $alt ? '' : 'b'` reads, on
        // every pass but the first, what the same line wrote on the pass before.
        if site.range.end() < offset {
            return None;
        }
        self.carried_round(hir, site, offset, never)
    }

    /// The same for a write *above* the position that does not reach it on the same pass: an
    /// earlier arm of the `if` whose later arm the read is in. `if ($line === 'a') { $state =
    /// 'first'; } elseif ($line === 'b') { ... $state ... }` reads the `'first'` of the pass before,
    /// and a reader asking only about writes below said the `elseif` could never see it -- a state
    /// machine over a loop read as stuck in the state it started in, which nobody could tell while a
    /// literal was a bare `non-falsy-string` and every state the same type. The caller asks this only
    /// where [`Self::reach_of`] said the write cannot have run before the position on this pass.
    pub(crate) fn carried_from_above(
        &self,
        hir: &FileHir,
        site: &WriteSite,
        offset: TextSize,
        never: NeverReturns<'_>,
    ) -> Option<TextSize> {
        if site.range.end() >= offset {
            return None;
        }
        self.carried_round(hir, site, offset, never)
    }

    fn carried_round(
        &self,
        hir: &FileHir,
        site: &WriteSite,
        offset: TextSize,
        never: NeverReturns<'_>,
    ) -> Option<TextSize> {
        // A write in a `do ... while`'s condition, read in its body: the pass after the first sees
        // it. Innermost-last does not matter here, since a condition holds no nested loop's body.
        if let Some(&(_, _, start, _)) = self.tested_last.iter().find(|(condition, body, _, _)| {
            condition.contains_range(site.range) && body.contains_inclusive(offset)
        }) {
            return Some(start);
        }
        let mut carried = None;
        for &node in &site.chain {
            let Node::Branch {
                range,
                construct,
                repeats,
                stops,
                again,
                ..
            } = &self.nodes[node]
            else {
                continue;
            };
            if *repeats
                && (range.contains_inclusive(offset)
                    || again.is_some_and(|again| again.contains_inclusive(offset)))
            {
                carried = Some(construct.start());
                continue;
            }
            // A branch the write is in that leaves the loop -- `$entry = FALSE; break;` -- has no
            // pass after it, so what it wrote never comes round. Asked with `break` counting and
            // `continue` not, because what matters here is exactly whether control reaches the top
            // again -- and a `continue` is the way there.
            if carried.is_some() && stops.holds(hir, never) {
                return None;
            }
        }
        carried
    }

    /// Where the innermost branch the write is in, and the position is not, ends.
    ///
    /// What a branch contributes to a join is what the name holds where control *leaves* it, not
    /// what the assignment put there: `if ($c) { $em = $this->find(); if (!$em) { throw ...; } }`
    /// hands the join a non-null `$em`, and reading the write alone hands it the `?T` the call
    /// declares. Symfony's `UniqueEntityValidator` is written exactly that way.
    ///
    /// Innermost, because that is the branch the guard is in. The chain is walked outwards-in, so
    /// the last one that does not hold the position is it.
    pub(crate) fn branch_end(&self, site: &WriteSite, offset: TextSize) -> Option<TextSize> {
        self.branch_of(site, offset).map(|range| range.end())
    }

    /// The innermost branch [`Self::branch_end`] names the end of, whole -- for a reader that has to
    /// look from inside it, which an offset at its end cannot say: see
    /// `walk::visit_preceding_within`.
    pub(crate) fn branch_of(&self, site: &WriteSite, offset: TextSize) -> Option<TextRange> {
        site.chain
            .iter()
            .rev()
            .find_map(|&node| match &self.nodes[node] {
                Node::Branch { range, .. } if !range.contains_inclusive(offset) => Some(*range),
                _ => None,
            })
    }

    /// Whether a `break` or `continue` beside `site` also skips `offset`: the innermost loop the
    /// write is in holds the read too, and no `switch` stands between the write and that loop -- a
    /// `break` inside a `case` leaves the `switch`, which may be exactly where the read is.
    pub(crate) fn same_pass(&self, site: &WriteSite, offset: TextSize) -> bool {
        for &node in site.chain.iter().rev() {
            match &self.nodes[node] {
                Node::Branch {
                    range,
                    repeats: true,
                    ..
                } => return range.contains_inclusive(offset),
                Node::SwitchArm { .. } => return false,
                _ => {}
            }
        }
        false
    }

    /// Whether the write sits in a loop body the position is outside of.
    ///
    /// What it decides is [`Scope::otherwise`]: the complement of a branch guard describes the path
    /// that skipped the write, and for a loop that path includes one where the body never ran at
    /// all. `$best = NULL; foreach (...) { if ($best === NULL) { $best = $row; } } $best->` reaches
    /// the read with the `NULL` when the list is empty, so the guard inside says nothing about it
    /// -- while the same guard read from *inside* the loop, past the write, is the whole answer.
    ///
    /// Answered off the write's own chain rather than from the position, because the chain is what
    /// [`Self::reach_of`] already walks and the question is the same one: which constructs the
    /// write is in that the reader is not.
    pub(crate) fn skipped_a_loop(&self, site: &WriteSite, offset: TextSize) -> bool {
        site.chain.iter().any(|&node| {
            matches!(
                &self.nodes[node],
                Node::Branch {
                    range,
                    repeats: true,
                    ..
                } if !range.contains_inclusive(offset)
            )
        })
    }

    /// Whether control that ran `earlier` cannot get to `offset` without running `later` after it,
    /// so that what `earlier` wrote is gone by the time the name is read there.
    ///
    /// Two writes in one branch are a sequence and not two operands of a join: `if ($multipart) {
    /// $content = explode('--', $content); $content = $content[2]; }` leaves a string whichever way
    /// the condition went. Both used to reach the join, because each on its own is only *possible*
    /// at the read, and the answer was `array|string` -- reported against every string parameter the
    /// name was then handed to, on code that has run for twenty years.
    ///
    /// Structural, as the reach rule is. `later` sits in no branch `earlier` is not also in, so
    /// leaving any branch around `earlier` the ordinary way arrives before `later`. Three things
    /// carry the earlier value past it all the same, and each refuses: a `break` or `continue`
    /// between the two, which leaves to after a loop or a `switch` or comes round to a read at the
    /// top of the next pass; a handler of a `try` both are in, when that is where the read is --
    /// [`handles`], the reach rule's own test; and a loop header, which runs once per pass.
    pub(crate) fn overwrites(
        &self,
        hir: &FileHir,
        body: BodyId,
        later: &WriteSite,
        earlier: &WriteSite,
        offset: TextSize,
    ) -> bool {
        if earlier.range.end() > later.range.start()
            || later.range.end() >= offset
            || !earlier.chain.starts_with(&later.chain)
        {
            return false;
        }
        let carried = later.chain.iter().any(|&node| match &self.nodes[node] {
            Node::Branch { .. } | Node::SwitchArm { .. } => false,
            Node::HeaderOf { .. } => true,
            Node::TryBody { try_stmt, .. } => handles(hir, *try_stmt, offset),
        });
        if carried {
            return false;
        }
        let jumps = self.body(body).map_or(&[][..], |one| one.jumps.as_slice());
        let first = jumps.partition_point(|&at| at < earlier.range.end());
        jumps.get(first).is_none_or(|&at| at >= later.range.start())
    }

    pub(crate) fn reach_of(
        &self,
        hir: &FileHir,
        site: &WriteSite,
        offset: TextSize,
        never: NeverReturns<'_>,
    ) -> Option<Reach> {
        let mut reach = Reach::Certain;
        // Whether the position sits inside a loop the write is also in, which decides what a `break`
        // written deeper means: it leaves past every position still in that loop, and reaches every
        // position after it. Set while walking outwards-in, so by the time an inner branch is judged
        // the loops around it have been seen.
        let mut inside_a_loop = false;
        for &node in &site.chain {
            match &self.nodes[node] {
                Node::Branch {
                    range,
                    construct,
                    exclusive,
                    leaves,
                    escapes,
                    repeats,
                    runs_first,
                    ..
                } => {
                    if range.contains_inclusive(offset) {
                        inside_a_loop |= *repeats;
                        continue;
                    }
                    if runs_first
                        .is_some_and(|first| site.range.end() <= first && offset > range.end())
                    {
                        continue;
                    }
                    let leaving = match inside_a_loop {
                        true => escapes,
                        false => leaves,
                    };
                    if (*exclusive && construct.contains_inclusive(offset))
                        || leaving.holds(hir, never)
                    {
                        return None;
                    }
                    reach = reach.inside(construct.start());
                }
                Node::HeaderOf { body, from } => {
                    if !body.is_some_and(|body| body.contains_inclusive(offset)) {
                        reach = reach.inside(*from);
                    }
                }
                Node::TryBody { try_stmt, from } => {
                    if handles(hir, *try_stmt, offset) {
                        if crate::reach::completes_the_try(hir, *try_stmt, site.expr) {
                            return None;
                        }
                        reach = reach.inside(*from);
                    }
                }
                Node::SwitchArm {
                    switch,
                    construct,
                    index,
                    range,
                    leaves,
                } => {
                    if range.is_some_and(|range| range.contains_inclusive(offset)) {
                        continue;
                    }
                    let arms = self.arms(*switch);
                    let holding = arms.iter().position(|arm| {
                        arm.range
                            .is_some_and(|range| range.contains_inclusive(offset))
                    });
                    let reached = match holding {
                        Some(holding) if *index < holding => arms[*index..holding]
                            .iter()
                            .all(|arm| !arm.leaves_with_break.holds(hir, never)),
                        Some(_) => true,
                        // A `case` label. PHP evaluates labels only while looking for the arm to
                        // enter, and falling through from one arm into the next skips the next
                        // label -- so no body has run when any label is read. A write in one reaches
                        // a label only by coming round a loop both are in, which is the carried
                        // write's rule (`carried_from_above`) and not this one. Symfony's
                        // `SessionHandlerFactory` rewrites its DSN as a connection in one arm and
                        // falls through, and the nine `str_starts_with($connection, ...)` labels
                        // below it each read the connection.
                        None if construct.contains(offset) => false,
                        None => true,
                    };
                    if (!reached && construct.contains_inclusive(offset))
                        || leaves.holds(hir, never)
                    {
                        return None;
                    }
                    reach = reach.inside(construct.start());
                }
            }
        }
        Some(reach)
    }

    pub(super) fn body(&self, body: BodyId) -> Option<&OneBody> {
        self.bodies
            .iter()
            .find(|(id, _)| *id == body)
            .map(|(_, facts)| facts)
    }

    pub(super) fn arms(&self, switch: StmtId) -> &[Arm] {
        self.switches
            .iter()
            .find(|(id, _)| *id == switch)
            .map_or(&[], |(_, arms)| arms)
    }

    // --- building ---
}
