//! Which locals have certainly been given a value by the time control reaches a place.
//!
//! The forward half of what "extract method" asks, beside [`crate::liveness`]. The question
//! [`bound_on_some_path`](crate::bound_on_some_path) does not answer: that one asks whether a value
//! *may* have arrived, which is what a type wants, and this one whether it *must* have -- because a
//! parameter needs something to pass. So a loop's body gives nothing, a branch gives what every
//! branch gives, and the right side of `&&` gives nothing at all.

use std::collections::BTreeSet;

use lspkit_arena::IdSlice;
use phrost_hir::{
    ExprId, FileHir, StmtId,
    body::{AssignOp, ExprData, StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange};

use crate::{
    children::{arguments_of, children},
    liveness::PassedAway,
    scope::Scope,
    walk::always_leaves,
};

/// The names given a value on every path that reaches `at`.
pub(crate) fn bound_before(
    hir: &FileHir,
    scope: &Scope,
    body: IdSlice<StmtId>,
    at: TextRange,
    passed: PassedAway<'_>,
) -> BTreeSet<Name> {
    let mut bound: BTreeSet<Name> = hir
        .param_list(scope.params())
        .iter()
        .map(|&id| hir.param(id).name.clone())
        .collect();
    Binding { hir, passed }.until(body, at, &mut bound);
    bound
}

/// The same, once the selected statements have run too.
pub(crate) fn bound_through(
    hir: &FileHir,
    scope: &Scope,
    body: IdSlice<StmtId>,
    statements: &[StmtId],
    at: TextRange,
    passed: PassedAway<'_>,
) -> BTreeSet<Name> {
    let mut bound = bound_before(hir, scope, body, at, passed);
    let binding = Binding { hir, passed };
    for &id in statements {
        binding.statement(id, &mut bound);
    }
    bound
}

/// The forward half: what has certainly been given a value.
struct Binding<'a> {
    hir: &'a FileHir,
    passed: PassedAway<'a>,
}

impl Binding<'_> {
    /// Everything bound on the way to `at`, stopping at the statement it begins in.
    fn until(&self, list: IdSlice<StmtId>, at: TextRange, bound: &mut BTreeSet<Name>) {
        for &id in self.hir.stmt_list(list) {
            let data = self.hir.stmt(id);
            if data.range().end() <= at.start() {
                self.statement(id, bound);
                continue;
            }
            if data.range().start() >= at.start() || !data.range().contains_range(at) {
                return;
            }
            let inside = |list: &IdSlice<StmtId>| {
                self.hir
                    .stmt_list(*list)
                    .iter()
                    .any(|&id| self.hir.stmt(id).range().contains_range(at))
                    || crate::walk::branch_range(self.hir, *list)
                        .is_some_and(|range| range.contains_range(at))
            };
            let Some(inner) = crate::walk::statement_bodies(self.hir, data)
                .into_iter()
                .find(inside)
            else {
                return;
            };
            self.header(data, bound);
            if let StmtData::Foreach { key, value, .. } = data {
                for &target in key.iter().chain([value]) {
                    self.target(target, bound);
                }
            }
            if let StmtData::Try { catches, .. } = data {
                for &catch in self.hir.catch_list(*catches) {
                    let catch = self.hir.catch(catch);
                    if catch.range.contains_range(at) {
                        bound.extend(catch.variable.clone());
                    }
                }
            }
            return self.until(inner, at, bound);
        }
    }

    /// What a statement evaluates before any list inside it.
    fn header(&self, data: &StmtData, bound: &mut BTreeSet<Name>) {
        match data {
            StmtData::If { condition, .. } => self.expression(*condition, bound),
            StmtData::While {
                condition,
                tested_first: true,
                ..
            } => self.expression(*condition, bound),
            StmtData::Foreach { subject, .. } | StmtData::Switch { subject, .. } => {
                self.expression(*subject, bound);
            }
            StmtData::For {
                init, conditions, ..
            } => {
                for &expr in self
                    .hir
                    .expr_list(*init)
                    .iter()
                    .chain(self.hir.expr_list(*conditions))
                {
                    self.expression(expr, bound);
                }
            }
            _ => {}
        }
    }

    fn list(&self, list: IdSlice<StmtId>, bound: &mut BTreeSet<Name>) {
        for &id in self.hir.stmt_list(list) {
            self.statement(id, bound);
        }
    }

    /// What has a value once the statement is behind.
    fn statement(&self, id: StmtId, bound: &mut BTreeSet<Name>) {
        let hir = self.hir;
        let data = hir.stmt(id);
        self.header(data, bound);
        match data {
            StmtData::Expr { expr, .. } => self.expression(*expr, bound),
            StmtData::Block { body, .. }
            | StmtData::While {
                body,
                tested_first: false,
                ..
            } => self.list(*body, bound),
            StmtData::If {
                then_branch,
                else_branch,
                ..
            } => self.joined(&[*then_branch, *else_branch], bound),
            StmtData::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let mut arms = vec![*body];
                arms.extend(
                    hir.catch_list(*catches)
                        .iter()
                        .map(|&catch| hir.catch(catch).body),
                );
                self.joined(&arms, bound);
                self.list(*finally, bound);
            }
            StmtData::Bind { bindings, .. } => {
                for &binding in hir.expr_list(*bindings) {
                    match hir.expr(binding) {
                        ExprData::Assign { target, .. } => self.target(*target, bound),
                        _ => self.target(binding, bound),
                    }
                }
            }
            // `unset($row)` takes the value away again.
            StmtData::Unmodelled {
                inner,
                kind: UnmodelledKind::Unset,
                ..
            } => {
                for &expr in hir.expr_list(*inner) {
                    if let ExprData::Variable { name, .. } = hir.expr(expr) {
                        bound.remove(name);
                    }
                }
            }
            StmtData::Unmodelled { inner, .. } => {
                for &expr in hir.expr_list(*inner) {
                    self.expression(expr, bound);
                }
            }
            // A loop may run no times, and a `switch` may match nothing.
            _ => {}
        }
    }

    /// What every one of `arms` that comes out at its end has bound.
    fn joined(&self, arms: &[IdSlice<StmtId>], bound: &mut BTreeSet<Name>) {
        let mut common: Option<BTreeSet<Name>> = None;
        for &arm in arms {
            if always_leaves(self.hir, arm, &|_, _| false) {
                continue;
            }
            let mut here = bound.clone();
            self.list(arm, &mut here);
            common = Some(match common {
                Some(common) => common.intersection(&here).cloned().collect(),
                None => here,
            });
        }
        if let Some(common) = common {
            *bound = common;
        }
    }

    fn expression(&self, expr: ExprId, bound: &mut BTreeSet<Name>) {
        let hir = self.hir;
        match hir.expr(expr) {
            ExprData::Assign {
                operator,
                target,
                value,
                ..
            } => {
                if !matches!(operator, AssignOp::Coalesce) {
                    self.expression(*value, bound);
                }
                self.target(*target, bound);
            }
            // Only the left side is certain to run.
            ExprData::Logical { left, .. } | ExprData::Coalesce { left, .. } => {
                self.expression(*left, bound);
            }
            ExprData::Conditional { condition, .. } => self.expression(*condition, bound),
            ExprData::Match { subject, .. } => self.expression(*subject, bound),
            ExprData::Closure { .. } => {}
            _ => {
                for value in arguments_of(hir, expr) {
                    if self.passed.may_write(value) {
                        self.target(value, bound);
                    }
                }
                for child in children(hir, expr) {
                    self.expression(child, bound);
                }
            }
        }
    }

    fn target(&self, target: ExprId, bound: &mut BTreeSet<Name>) {
        let hir = self.hir;
        if let Some(written) = crate::binding::bound_by(hir, target) {
            bound.insert(written.name().clone());
        } else if let ExprData::ArrayLiteral { elements, .. } = hir.expr(target) {
            for &element in hir.expr_list(*elements) {
                match hir.expr(element) {
                    ExprData::ArrayElement { value, .. } => self.target(*value, bound),
                    _ => self.target(element, bound),
                }
            }
        }
    }
}
