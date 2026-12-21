//! Which locals a run of statements still needs the value of, read backwards.
//!
//! The ordinary live-variable walk, over the statement tree rather than a graph: PHP has no block
//! scope and -- `goto` aside, which the one caller refuses -- no control the tree does not show.
//! Where the tree is unsure the walk takes every path: a `break` does not carry its level, so it is
//! taken to reach the end and the start of every loop around it.

use std::collections::BTreeSet;

use lspkit_arena::IdSlice;
use phrost_hir::{
    ExprId, FileHir, StmtId,
    body::{ArrayElementKind, AssignOp, ExprData, StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange};

use crate::{
    binding::bound_by,
    children::{arguments_of, children},
};

pub(crate) type Names = BTreeSet<Name>;

/// Whether a call may write the local written as this argument, asked of whoever can look the
/// callee up. `true` where nothing is known about it: see the module docs of
/// [`detachable`](crate::detachable).
#[derive(Clone, Copy)]
pub struct PassedAway<'a>(pub &'a dyn Fn(ExprId) -> bool);

impl std::fmt::Debug for PassedAway<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PassedAway")
    }
}

impl PassedAway<'_> {
    pub(crate) fn may_write(self, argument: ExprId) -> bool {
        (self.0)(argument)
    }
}

/// What is wanted at the point a caller asked about.
#[derive(Clone, Default, Debug)]
pub(crate) struct Watched {
    pub(crate) live: Names,
    /// What a handler around the point reads, should something there throw.
    pub(crate) on_a_throw: Names,
}

pub(crate) struct Liveness<'a> {
    hir: &'a FileHir,
    passed: PassedAway<'a>,
    /// Every local written, whatever wrote it.
    pub(crate) writes: Names,
    /// Every local `unset()` whole.
    pub(crate) unset: Names,
    /// Every local passed where a call may write it.
    pub(crate) filled_by_a_call: Names,
    watching: Option<StmtId>,
    watched: Option<Watched>,
    /// What is live where each loop or `switch` around the point goes next.
    jumps: Vec<Names>,
    on_a_throw: Names,
    /// What a `finally` reads, which a `return` still runs.
    on_a_return: Names,
}

impl<'a> Liveness<'a> {
    pub(crate) fn new(hir: &'a FileHir, passed: PassedAway<'a>) -> Self {
        Self {
            hir,
            passed,
            writes: Names::new(),
            unset: Names::new(),
            filled_by_a_call: Names::new(),
            watching: None,
            watched: None,
            jumps: Vec::new(),
            on_a_throw: Names::new(),
            on_a_return: Names::new(),
        }
    }

    /// Keep what is live just after `statement`, for [`Self::watched`].
    pub(crate) fn watching(mut self, statement: StmtId) -> Self {
        self.watching = Some(statement);
        self
    }

    pub(crate) fn watched(self) -> Option<Watched> {
        self.watched
    }

    /// What is live before `list`, given what is live after it.
    pub(crate) fn list(&mut self, list: IdSlice<StmtId>, after: &Names) -> Names {
        self.run(self.hir.stmt_list(list), after)
    }

    pub(crate) fn run(&mut self, statements: &[StmtId], after: &Names) -> Names {
        let mut live = after.clone();
        for &id in statements.iter().rev() {
            if self.watching == Some(id) {
                // Added to rather than replaced: a loop is walked until it settles, and every pass
                // over it knows more than the last.
                let watched = self.watched.get_or_insert_default();
                watched.live.extend(live.iter().cloned());
                watched.on_a_throw.extend(self.on_a_throw.iter().cloned());
            }
            live = self.statement(id, live);
            live.extend(self.on_a_throw.iter().cloned());
        }
        live
    }

    fn statement(&mut self, id: StmtId, after: Names) -> Names {
        let hir = self.hir;
        match hir.stmt(id) {
            StmtData::Expr { expr, .. } => self.expression(*expr, &after),
            StmtData::Return { value, .. } => {
                let after = self.on_a_return.clone();
                match value {
                    Some(value) => self.expression(*value, &after),
                    None => after,
                }
            }
            StmtData::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let mut either = self.list(*then_branch, &after);
                either.extend(self.list(*else_branch, &after));
                self.expression(*condition, &either)
            }
            StmtData::Foreach {
                subject,
                key,
                value,
                body,
                ..
            } => {
                let head = self.looped(&after, |this, head| {
                    let inside = this.list(*body, head);
                    let mut live = this.target(*value, inside);
                    if let Some(key) = key {
                        live = this.target(*key, live);
                    }
                    live
                });
                // `as &$row` writes the elements of what is looped over.
                if matches!(hir.expr(*value), ExprData::Reference { .. })
                    && let Some(bound) = bound_by(hir, *subject)
                {
                    self.writes.insert(bound.name().clone());
                }
                self.expression(*subject, &head)
            }
            StmtData::While {
                condition,
                body,
                tested_first,
                ..
            } => match tested_first {
                true => {
                    let head = self.looped(&after, |this, head| {
                        let inside = this.list(*body, head);
                        let mut either = after.clone();
                        either.extend(inside);
                        this.expression(*condition, &either)
                    });
                    let mut either = after.clone();
                    either.extend(head);
                    self.expression(*condition, &either)
                }
                false => self.looped(&after, |this, head| {
                    let mut either = after.clone();
                    either.extend(head.iter().cloned());
                    let tested = this.expression(*condition, &either);
                    this.list(*body, &tested)
                }),
            },
            StmtData::For {
                init,
                conditions,
                step,
                body,
                ..
            } => {
                let head = self.looped(&after, |this, head| {
                    let stepped = this.all(hir.expr_list(*step), head.clone());
                    let mut either = this.list(*body, &stepped);
                    either.extend(after.iter().cloned());
                    this.all(hir.expr_list(*conditions), either)
                });
                self.all(hir.expr_list(*init), head)
            }
            StmtData::Block { body, .. } => self.list(*body, &after),
            StmtData::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let after = self.list(*finally, &after);
                let (throwing, returning) = (self.on_a_throw.clone(), self.on_a_return.clone());
                if !hir.stmt_list(*finally).is_empty() {
                    self.on_a_throw.extend(after.iter().cloned());
                    self.on_a_return.extend(after.iter().cloned());
                }
                let mut handled = self.on_a_throw.clone();
                for &catch in hir.catch_list(*catches) {
                    let catch = hir.catch(catch);
                    let mut live = self.list(catch.body, &after);
                    if let Some(variable) = &catch.variable {
                        live.remove(variable);
                        self.writes.insert(variable.clone());
                    }
                    handled.extend(live);
                }
                self.on_a_throw = handled;
                let live = self.list(*body, &after);
                self.on_a_throw = throwing;
                self.on_a_return = returning;
                live
            }
            StmtData::Switch { subject, cases, .. } => {
                self.jumps.push(after.clone());
                let mut below = after.clone();
                let mut any = after;
                for &case in hir.switch_case_list(*cases).iter().rev() {
                    let case = hir.switch_case(case);
                    below = self.list(case.body, &below);
                    any.extend(below.iter().cloned());
                    any = self.all(hir.expr_list(case.conditions), any);
                }
                self.jumps.pop();
                self.expression(*subject, &any)
            }
            StmtData::Leave { .. } => self.jumps.iter().flatten().cloned().collect(),
            StmtData::Annotation { .. } => after,
            StmtData::Bind { bindings, .. } => {
                let mut live = after;
                for &binding in hir.expr_list(*bindings).iter().rev() {
                    live = match hir.expr(binding) {
                        ExprData::Assign { .. } => self.expression(binding, &live),
                        _ => self.target(binding, live),
                    };
                }
                live
            }
            StmtData::Unmodelled {
                inner,
                kind: UnmodelledKind::Unset,
                ..
            } => {
                let mut live = after;
                for &expr in hir.expr_list(*inner).iter().rev() {
                    if let ExprData::Variable { name, .. } = hir.expr(expr) {
                        self.unset.insert(name.clone());
                        live.remove(name);
                        continue;
                    }
                    if let Some(bound) = bound_by(hir, expr) {
                        self.writes.insert(bound.name().clone());
                    }
                    live = self.expression(expr, &live);
                }
                live
            }
            StmtData::Unmodelled { inner, .. } => self.all(hir.expr_list(*inner), after),
        }
    }

    /// One loop, walked until another pass over it adds nothing. `pass` is given what is live at
    /// the head and answers the same, once more round.
    fn looped(&mut self, after: &Names, mut pass: impl FnMut(&mut Self, &Names) -> Names) -> Names {
        let mut head = after.clone();
        loop {
            self.jumps.push(head.clone());
            let mut again = pass(self, &head);
            self.jumps.pop();
            again.extend(head.iter().cloned());
            if again == head {
                return head;
            }
            head = again;
        }
    }

    fn all(&mut self, exprs: &[ExprId], after: Names) -> Names {
        exprs
            .iter()
            .rev()
            .fold(after, |live, &expr| self.expression(expr, &live))
    }

    /// An expression that may not run: what is live before it, whichever way that went.
    fn perhaps(&mut self, expr: ExprId, after: &Names) -> Names {
        let mut live = self.expression(expr, after);
        live.extend(after.iter().cloned());
        live
    }

    pub(crate) fn expression(&mut self, expr: ExprId, after: &Names) -> Names {
        let hir = self.hir;
        match hir.expr(expr) {
            ExprData::Variable { name, .. } => {
                let mut live = after.clone();
                if is_a_local(name) {
                    live.insert(name.clone());
                }
                live
            }
            ExprData::Assign {
                operator: AssignOp::Coalesce,
                target,
                value,
                ..
            } => {
                let live = self.perhaps(*value, after);
                self.written(*target);
                self.expression(*target, &live)
            }
            ExprData::Assign { target, value, .. } => {
                let live = self.target(*target, after.clone());
                if let ExprData::Reference { value, .. } = hir.expr(*value) {
                    self.written(*value);
                }
                self.expression(*value, &live)
            }
            ExprData::CompoundAssign { target, value, .. } => {
                self.written(*target);
                let live = self.expression(*target, after);
                match value {
                    Some(value) => self.expression(*value, &live),
                    None => live,
                }
            }
            ExprData::Logical { left, right, .. } | ExprData::Coalesce { left, right, .. } => {
                let live = self.perhaps(*right, after);
                self.expression(*left, &live)
            }
            ExprData::Conditional {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let mut live = self.perhaps(*else_branch, after);
                if let Some(then_branch) = then_branch {
                    live.extend(self.expression(*then_branch, after));
                }
                self.expression(*condition, &live)
            }
            ExprData::Match { subject, arms, .. } => {
                let mut live = after.clone();
                for &arm in hir.match_arm_list(*arms).iter().rev() {
                    let arm = hir.match_arm(arm);
                    live.extend(self.expression(arm.body, after));
                    for &condition in hir.expr_list(arm.conditions).iter().rev() {
                        live = self.perhaps(condition, &live);
                    }
                }
                self.expression(*subject, &live)
            }
            ExprData::Closure { captures, .. } => {
                let mut live = after.clone();
                live.extend(named_at(hir, expr).into_iter().map(|(_, name)| name));
                for &capture in hir.expr_list(*captures) {
                    if let ExprData::Reference { value, .. } = hir.expr(capture) {
                        self.written(*value);
                    }
                    live = self.expression(capture, &live);
                }
                live
            }
            _ => {
                let mut live = after.clone();
                for argument in arguments_of(hir, expr) {
                    if self.passed.may_write(argument) {
                        self.written(argument);
                        if let ExprData::Variable { name, .. } = hir.expr(argument) {
                            self.filled_by_a_call.insert(name.clone());
                        }
                    }
                }
                live = self.all(&children(hir, expr), live);
                // `$this->{$name}`, `compact('name')`: read whatever else happens.
                live.extend(named_at(hir, expr).into_iter().map(|(_, name)| name));
                live
            }
        }
    }

    fn written(&mut self, target: ExprId) {
        if let Some(bound) = bound_by(self.hir, target)
            && is_a_local(bound.name())
        {
            self.writes.insert(bound.name().clone());
        }
    }

    /// What is live before a value is put into `target`.
    fn target(&mut self, target: ExprId, after: Names) -> Names {
        let hir = self.hir;
        self.written(target);
        match hir.expr(target) {
            ExprData::Variable { name, .. } => {
                let mut live = after;
                live.remove(name);
                live
            }
            ExprData::Reference { value, .. } => self.target(*value, after),
            ExprData::ArrayLiteral { elements, .. } => {
                let mut live = after;
                for &element in hir.expr_list(*elements).iter().rev() {
                    live = match hir.expr(element) {
                        ExprData::ArrayElement { kind, value, .. } => {
                            let live = self.target(*value, live);
                            match kind {
                                ArrayElementKind::ComputedKey { key } => {
                                    self.expression(*key, &live)
                                }
                                _ => live,
                            }
                        }
                        _ => self.target(element, live),
                    };
                }
                live
            }
            // `$rows['a'] = 1` keeps the rest of `$rows`, so what it held is still wanted.
            _ => self.expression(target, &after),
        }
    }
}

/// `$this` and the superglobals are there in every method, so neither is handed anywhere.
fn is_a_local(name: &Name) -> bool {
    name.as_str() != "this" && !phrost_model::SUPERGLOBALS.contains(&name.as_str())
}

/// The locals an expression names itself, its children's aside: a variable, what `compact()`
/// collects, and what a closure takes from the scope around it.
pub(crate) fn named_at(hir: &FileHir, expr: ExprId) -> Vec<(TextRange, Name)> {
    match hir.expr(expr) {
        ExprData::Variable { name, range } if is_a_local(name) => vec![(*range, name.clone())],
        // The captures of a `function` are children, visited by whoever is walking.
        ExprData::Closure {
            kind,
            params,
            body,
            range,
            ..
        } if kind.is_arrow() => {
            let own: Vec<&Name> = hir
                .param_list(*params)
                .iter()
                .map(|&id| &hir.param(id).name)
                .collect();
            let mut found = Vec::new();
            crate::walk::visit_statements(hir, hir.body(*body).statements, &mut |hir, expr| {
                found.extend(named_at(hir, expr));
            });
            found.retain(|(_, name)| !own.contains(&name));
            // Where the closure is, not where it names them: that is when they are taken.
            found.into_iter().map(|(_, name)| (*range, name)).collect()
        }
        ExprData::FunctionCall { .. } => crate::occurrences::compacted_names(hir, expr)
            .map(|(name, range)| (range, name.clone()))
            .collect(),
        _ => Vec::new(),
    }
}
