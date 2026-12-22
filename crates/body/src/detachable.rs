//! Statements, or one expression, that could become a method of their own.
//!
//! The half of "extract method" a body can answer: *what* the selection covers, which locals have
//! to be handed in, which have to be handed back, and whether control leaves it in a way a call
//! cannot. What the types are and what the edit looks like belong further up.
//!
//! # What goes in and what comes back
//!
//! A local is handed in when the selection may read the value it held before, and handed back when
//! the selection may write it and something may read it afterwards. "Afterwards" is a question
//! about paths and not about lines: inside a loop, a read *above* the selection runs after it on
//! the next pass. So both come from [`Liveness`], the ordinary backward walk over the statement
//! tree, run twice -- over the whole body to learn what is wanted after the selection, and over the
//! selection to learn what it wants.
//!
//! Every guess leans the same way. A path that may not exist is walked, and a call nothing is known
//! about may write what it is passed: each costs a value handed over that nobody needed, where the
//! other mistake is a value quietly lost.
//!
//! # A name that is another name
//!
//! `$row` after `foreach ($rows as &$row)`, a `&$form` parameter, a `global`: writing one writes
//! something else as well, and a copy handed to a method would stop doing that. Such a name is
//! handed over *by reference*, which is exactly what it already was.

use std::collections::BTreeSet;

use lspkit_arena::IdSlice;
use phrost_hir::{
    ExprId, FileHir, StmtId,
    body::{AssignOp, ExprData, StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange};

use crate::{
    aliases::Aliases,
    certainly_bound::{bound_before, bound_through},
    extractable::is_an_elseif,
    liveness::{Liveness, PassedAway},
    scope::{Scope, ScopeKind},
    walk::{visit_every_statement, visit_one_statement, visit_statements},
};

/// A selection that could be a method, and what moving it needs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Detachable {
    /// From the first statement's first byte to the last one's last, or the expression's own range.
    pub range: TextRange,
    /// The one expression selected. `None` for statements.
    pub expression: Option<ExprId>,
    /// In the order the selection first mentions them.
    pub inputs: Vec<DetachedInput>,
    /// The locals the code after the selection still reads. Empty for an expression.
    pub outputs: Vec<Name>,
    /// The `$total = ` its last statement opens with, where that is the one local handed back and a
    /// `return` can stand there instead.
    pub ends_assigning: Option<TextRange>,
    pub returns: DetachedReturns,
    /// Every `break` and `continue` in the selection, with how many loops of the selection's own
    /// are around it. One that names more levels than that leaves the selection, and how many it
    /// names is in the text and not here.
    pub jumps: Vec<(TextRange, usize)>,
}

/// One local the selection reads from outside itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DetachedInput {
    pub name: Name,
    /// See the module docs on names that are other names.
    pub by_reference: bool,
    /// Tied to a `global` or a `static`, which hold null until something writes them -- whatever
    /// the writes this body shows would say.
    pub is_bound_elsewhere: bool,
}

/// How the selection's own `return`s have to come out at the call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetachedReturns {
    /// It has none: control goes on after it.
    Never,
    /// It has none and nothing runs after it either: every path throws.
    Throws,
    /// Every path through it returns a value, so the call is itself returned.
    Always,
    /// It returns nothing on some paths, and it is the last thing in the body -- so returning from
    /// the new method and carrying on after the call are the same.
    AtTheEnd,
}

/// The selection at `at` that could become a method, if it can.
///
/// `passed` says what a call may do to a local written as its argument.
pub fn detachable_at(hir: &FileHir, at: TextRange, passed: PassedAway<'_>) -> Option<Detachable> {
    if at.is_empty() {
        return None;
    }
    let chain = Scope::chain_at(hir, at.start());
    // A closure's body is left out: what `$this` is there is whoever binds it, and a call to a
    // private method of the class around it may be a call on somebody else's object.
    let [scope] = chain.as_slice() else {
        return None;
    };
    if !matches!(scope.kind(), ScopeKind::Declaration)
        || crate::occurrences::hides_variables(hir, scope)
        || jumps_about(hir, scope)
    {
        return None;
    }
    let body = hir.body(scope.body()).statements;
    if let Some(run) = Run::at(hir, body, at) {
        return run.detached(hir, scope, body, passed);
    }
    selected_expression(hir, scope, body, at, passed)
}

/// A `goto`, or a label one could reach: what runs after what is then not in the tree at all.
pub(crate) fn jumps_about(hir: &FileHir, scope: &Scope) -> bool {
    let mut found = false;
    visit_every_statement(hir, hir.body(scope.body()).statements, &mut |hir, id| {
        found |= matches!(
            hir.stmt(id),
            StmtData::Unmodelled {
                kind: UnmodelledKind::Statement,
                passage: phrost_hir::body::Passage::Elsewhere | phrost_hir::body::Passage::Arrival,
                ..
            }
        );
    });
    found
}

/// Neighbouring statements of one list.
pub(crate) struct Run<'h> {
    pub(crate) statements: &'h [StmtId],
    /// Whether nothing in the body runs after the last of them.
    ends_the_body: bool,
    /// Whether they are inside a `try` whose handlers could see a local half-way written.
    pub(crate) range: TextRange,
}

impl<'h> Run<'h> {
    /// The statements `at` covers whole, in the innermost list where it covers any. `None` where it
    /// cuts one.
    pub(crate) fn at(hir: &'h FileHir, list: IdSlice<StmtId>, at: TextRange) -> Option<Self> {
        Self::within(hir, list, at, true)
    }

    fn within(
        hir: &'h FileHir,
        list: IdSlice<StmtId>,
        at: TextRange,
        ends_the_body: bool,
    ) -> Option<Self> {
        let all = hir.stmt_list(list);
        let touched = |&id: &StmtId| {
            let range = hir.stmt(id).range();
            range.start() < at.end() && at.start() < range.end()
        };
        let first = all.iter().position(touched)?;
        let last = all.iter().rposition(touched)?;
        let statements = &all[first..=last];
        let is_last = last + 1 == all.len();
        if statements
            .iter()
            .all(|&id| at.contains_range(hir.stmt(id).range()))
        {
            let (from, to) = (hir.stmt(all[first]).range(), hir.stmt(all[last]).range());
            // `elseif (...) {...}` is a clause of the statement above it, not a statement.
            if is_an_elseif(hir, all[first], from) {
                return None;
            }
            return Some(Self {
                statements,
                ends_the_body: ends_the_body && is_last,
                range: TextRange::new(from.start(), to.end()),
            });
        }
        let [only] = statements else {
            return None;
        };
        let data = hir.stmt(*only);
        // Through an `if` or a block the end of the inner list is the end of the outer one. Through
        // a loop it is the next pass, and a `switch` or a `try` is not worth the argument.
        let carries = ends_the_body
            && is_last
            && matches!(data, StmtData::If { .. } | StmtData::Block { .. });
        crate::walk::statement_bodies(hir, data)
            .into_iter()
            .find_map(|inner| Self::within(hir, inner, at, carries))
    }

    fn detached(
        &self,
        hir: &FileHir,
        scope: &Scope,
        body: IdSlice<StmtId>,
        passed: PassedAway<'_>,
    ) -> Option<Detachable> {
        let last = *self.statements.last()?;

        let mut whole = Liveness::new(hir, passed).watching(last);
        whole.list(body, &BTreeSet::new());
        let after = whole.watched()?;

        let mut own = Liveness::new(hir, passed);
        let returns = self.returns(hir)?;
        // A selection control never comes out of has nothing after it, whatever the walk above found on
        // the paths it could not rule out.
        let wanted = match returns {
            DetachedReturns::Always | DetachedReturns::Throws => BTreeSet::new(),
            _ => after.live.clone(),
        };
        own.run(self.statements, &wanted);

        if own.unset.iter().any(|name| wanted.contains(name)) {
            return None;
        }
        let aliases = Aliases::of(hir, scope, self.range);
        if self.leaves_an_alias(hir, body, &aliases) {
            return None;
        }

        let handed_back: Vec<Name> = own
            .writes
            .iter()
            .filter(|name| wanted.contains(*name) && !aliases.outside.contains(*name))
            .cloned()
            .collect();
        // Thrown out of half-way, the call has assigned nothing, and a handler that reads the local
        // would see what it held before.
        if own
            .writes
            .iter()
            .any(|name| after.on_a_throw.contains(name) && !aliases.outside.contains(name))
        {
            return None;
        }

        let kept: BTreeSet<Name> = handed_back.iter().cloned().collect();
        let mut again = Liveness::new(hir, passed);
        let read = again.run(self.statements, &kept);
        let bound = bound_before(hir, scope, body, self.range, passed);
        let mentioned = self.mentioned(hir);
        let mut inputs = Vec::new();
        for name in &mentioned {
            let by_reference = aliases.outside.contains(name)
                && (own.writes.contains(name) || !aliases.parameters.contains(name));
            if !by_reference && !read.contains(name) {
                continue;
            }
            if !bound.contains(name) {
                // Nothing has given it a value on some path here. Inside a method that is a
                // parameter with nothing to pass, which PHP warns about where the code did not --
                // except where the first thing that touches it is a call that fills it.
                if own.filled_by_a_call.contains(name) && !by_reference {
                    continue;
                }
                return None;
            }
            inputs.push(DetachedInput {
                name: name.clone(),
                by_reference,
                is_bound_elsewhere: aliases.bound_elsewhere.contains(name),
            });
        }

        let mut outputs = handed_back;
        outputs.sort_by_key(|name| mentioned.iter().position(|seen| seen == name));
        // A local the selection only *may* write, and that held nothing before, would be handed
        // back without ever having been given a value.
        let sure = bound_through(hir, scope, body, self.statements, self.range, passed);
        if outputs.iter().any(|name| !sure.contains(name)) {
            return None;
        }

        let ends_assigning = match outputs.as_slice() {
            // A name tied to another one has to be written, not only answered with.
            [only] if !aliases.made_inside.contains(only) => Self::assigning(hir, last, only),
            _ => None,
        };
        Some(Detachable {
            range: self.range,
            expression: None,
            inputs,
            outputs,
            ends_assigning,
            returns,
            jumps: self.jumps(hir),
        })
    }

    /// Everything in front of the value, where `statement` is `$name = <value>;` and nothing else.
    fn assigning(hir: &FileHir, statement: StmtId, name: &Name) -> Option<TextRange> {
        let StmtData::Expr { expr, range } = hir.stmt(statement) else {
            return None;
        };
        let ExprData::Assign {
            operator: AssignOp::Plain,
            target,
            value,
            // `/** @var Order $order */` above it types the variable, and would be left typing
            // nothing.
            doc_type_ref: None,
            ..
        } = hir.expr(*expr)
        else {
            return None;
        };
        let written =
            matches!(hir.expr(*target), ExprData::Variable { name: to, .. } if to == name);
        (written && !matches!(hir.expr(*value), ExprData::Reference { .. }))
            .then(|| TextRange::new(range.start(), hir.expr(*value).range().start()))
    }

    /// How its `return`s come out, or `None` where a call cannot say what they said.
    fn returns(&self, hir: &FileHir) -> Option<DetachedReturns> {
        let (mut with_value, mut bare) = (false, false);
        for &id in self.statements {
            let mut look = |hir: &FileHir, id: StmtId| {
                if let StmtData::Return { value, .. } = hir.stmt(id) {
                    match value {
                        Some(_) => with_value = true,
                        None => bare = true,
                    }
                }
            };
            look(hir, id);
            for list in crate::walk::statement_bodies(hir, hir.stmt(id)) {
                visit_every_statement(hir, list, &mut look);
            }
        }
        match (with_value, bare) {
            (false, false) if self.leaves(hir) => Some(DetachedReturns::Throws),
            (false, false) => Some(DetachedReturns::Never),
            (true, false) => self.leaves(hir).then_some(DetachedReturns::Always),
            (false, true) => self.ends_the_body.then_some(DetachedReturns::AtTheEnd),
            (true, true) => None,
        }
    }

    /// Whether a name tied to another one here is named again once the selection is done.
    ///
    /// The tie ends with the method that made it, and it is not only a read that would notice: a
    /// `$row = ...` after `foreach ($rows as &$row)` writes the last of `$rows`. `unset($row)` is
    /// what an author who knows that writes, and it takes a plain local just as well.
    fn leaves_an_alias(&self, hir: &FileHir, body: IdSlice<StmtId>, aliases: &Aliases) -> bool {
        if aliases.made_inside.is_empty() {
            return false;
        }
        // Everything in a loop around the selection comes after it, on the next pass.
        let mut later = TextRange::new(self.range.end(), self.range.end());
        let mut unset: Vec<TextRange> = Vec::new();
        visit_every_statement(hir, body, &mut |hir, id| {
            let data = hir.stmt(id);
            match data {
                StmtData::Foreach { range, .. }
                | StmtData::For { range, .. }
                | StmtData::While { range, .. }
                    if range.contains_range(self.range) && *range != self.range =>
                {
                    later = later.cover(*range);
                }
                StmtData::Unmodelled {
                    kind: UnmodelledKind::Unset,
                    range,
                    ..
                } => unset.push(*range),
                _ => {}
            }
        });
        let mut found = false;
        visit_statements(hir, body, &mut |hir, expr| {
            for (at, name) in crate::liveness::named_at(hir, expr) {
                found |= aliases.made_inside.contains(&name)
                    && !self.range.contains_range(at)
                    && at.start() >= later.start()
                    && !unset.iter().any(|range| range.contains_range(at));
            }
        });
        found
    }

    fn leaves(&self, hir: &FileHir) -> bool {
        self.statements
            .iter()
            .any(|&id| crate::walk::statement_leaves(hir, id, false, &|_, _| false))
    }

    /// Every local the statements name, in the order they first do.
    fn mentioned(&self, hir: &FileHir) -> Vec<Name> {
        let mut found: Vec<(TextRange, Name)> = Vec::new();
        for &id in self.statements {
            visit_one_statement(hir, id, &mut |hir, expr| {
                found.extend(crate::liveness::named_at(hir, expr));
            });
        }
        in_order(found)
    }

    fn jumps(&self, hir: &FileHir) -> Vec<(TextRange, usize)> {
        fn walk(hir: &FileHir, id: StmtId, depth: usize, out: &mut Vec<(TextRange, usize)>) {
            let data = hir.stmt(id);
            if let StmtData::Leave { range, .. } = data {
                out.push((*range, depth));
            }
            // PHP counts a `switch` as a loop for both words.
            let inner = depth
                + usize::from(matches!(
                    data,
                    StmtData::Foreach { .. }
                        | StmtData::For { .. }
                        | StmtData::While { .. }
                        | StmtData::Switch { .. }
                ));
            for list in crate::walk::statement_bodies(hir, data) {
                for &id in hir.stmt_list(list) {
                    walk(hir, id, inner, out);
                }
            }
        }
        let mut out = Vec::new();
        for &id in self.statements {
            walk(hir, id, 0, &mut out);
        }
        out
    }
}

/// The expression `at` covers exactly, when a call may stand where it does.
fn selected_expression(
    hir: &FileHir,
    scope: &Scope,
    body: IdSlice<StmtId>,
    at: TextRange,
    passed: PassedAway<'_>,
) -> Option<Detachable> {
    let mut found = None;
    let mut refused = false;
    visit_statements(hir, body, &mut |hir, expr| {
        let data = hir.expr(expr);
        if data.range() == at && crate::extractable::worth_lifting(data) && found.is_none() {
            found = Some(expr);
        }
        // Places rather than values: what is assigned to, taken a reference of, asked about by
        // `isset`, or written by the call it is passed to.
        let mut place = |id: ExprId| {
            let range = hir.expr(id).range();
            refused |= range.start() == at.start() && range.contains_range(at);
        };
        match data {
            ExprData::Assign { target, .. } | ExprData::CompoundAssign { target, .. } => {
                place(*target);
            }
            ExprData::Reference { value, .. } => place(*value),
            ExprData::NullTest {
                value,
                kind: phrost_hir::body::NullTestKind::Isset,
                ..
            } => place(*value),
            _ => {
                for value in crate::children::arguments_of(hir, expr) {
                    if passed.may_write(value) {
                        place(value);
                    }
                }
            }
        }
    });
    let expression = found.filter(|_| !refused)?;
    visit_every_statement(hir, body, &mut |hir, id| {
        refused |= match hir.stmt(id) {
            // Constant expressions, which no call may stand in.
            StmtData::Unmodelled {
                kind: UnmodelledKind::Declaration,
                range,
                ..
            }
            | StmtData::Unmodelled {
                kind: UnmodelledKind::Unset,
                range,
                ..
            }
            | StmtData::Bind { range, .. } => range.contains_range(at),
            StmtData::Foreach {
                subject,
                key,
                value,
                ..
            } => {
                let by_reference = matches!(hir.expr(*value), ExprData::Reference { .. });
                key.iter()
                    .chain([value])
                    .chain(by_reference.then_some(subject))
                    .any(|&id| hir.expr(id).range().contains_range(at))
            }
            _ => false,
        };
    });
    if refused {
        return None;
    }

    let mut own = Liveness::new(hir, passed);
    let read = own.expression(expression, &BTreeSet::new());
    // A write would have to come back beside the value, which an expression has no room for.
    if !own.writes.is_empty() || !own.unset.is_empty() {
        return None;
    }
    let bound = bound_before(hir, scope, body, at, passed);
    if read.iter().any(|name| !bound.contains(name)) {
        return None;
    }
    let mut mentioned = Vec::new();
    crate::walk::visit_expression(hir, expression, &mut |hir, expr| {
        mentioned.extend(crate::liveness::named_at(hir, expr));
    });
    let elsewhere = Aliases::of(hir, scope, at).bound_elsewhere;
    Some(Detachable {
        range: at,
        expression: Some(expression),
        inputs: in_order(mentioned)
            .into_iter()
            .filter(|name| read.contains(name))
            .map(|name| DetachedInput {
                is_bound_elsewhere: elsewhere.contains(&name),
                name,
                by_reference: false,
            })
            .collect(),
        outputs: Vec::new(),
        ends_assigning: None,
        returns: DetachedReturns::Never,
        jumps: Vec::new(),
    })
}

fn in_order(mut found: Vec<(TextRange, Name)>) -> Vec<Name> {
    found.sort_by_key(|(range, _)| range.start());
    let mut names: Vec<Name> = Vec::new();
    for (_, name) in found {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
