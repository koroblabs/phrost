//! Which names of a body are other names: `$alias = &$row`, `as &$row`, `global`, `static`, and a
//! by-reference parameter. Writing one writes something else as well.

use std::collections::BTreeSet;

use phrost_hir::{
    FileHir,
    body::{ExprData, StmtData},
};
use phrost_model::{Name, TextRange};

use crate::{
    scope::Scope,
    walk::{visit_every_statement, visit_statements},
};

/// The names of a body that share their value with something else.
pub(crate) struct Aliases {
    /// Made one outside the selection, a by-reference parameter included.
    pub(crate) outside: BTreeSet<Name>,
    /// Those of [`Self::outside`] that are only a parameter: reading one is reading a value.
    pub(crate) parameters: BTreeSet<Name>,
    pub(crate) made_inside: BTreeSet<Name>,
    /// By a `global` or a `static`.
    pub(crate) bound_elsewhere: BTreeSet<Name>,
}

impl Aliases {
    pub(crate) fn of(hir: &FileHir, scope: &Scope, selection: TextRange) -> Self {
        let mut this = Self {
            outside: BTreeSet::new(),
            parameters: BTreeSet::new(),
            made_inside: BTreeSet::new(),
            bound_elsewhere: BTreeSet::new(),
        };
        let statements = hir.body(scope.body()).statements;
        let mut note = |name: &Name, at: TextRange| {
            match selection.contains_range(at) {
                true => this.made_inside.insert(name.clone()),
                false => this.outside.insert(name.clone()),
            };
        };
        visit_statements(hir, statements, &mut |hir, expr| match hir.expr(expr) {
            // `$alias = &$row` ties both names; `[&$row]`, `use (&$row)` and `as &$row` tie one.
            ExprData::Assign { target, value, .. }
                if matches!(hir.expr(*value), ExprData::Reference { .. }) =>
            {
                if let ExprData::Variable { name, range } = hir.expr(*target) {
                    note(name, *range);
                }
            }
            ExprData::Reference { value, range } => {
                if let Some(bound) = crate::binding::bound_by(hir, *value) {
                    note(bound.name(), *range);
                }
            }
            _ => {}
        });
        let mut elsewhere = BTreeSet::new();
        visit_every_statement(hir, statements, &mut |hir, id| {
            if let StmtData::Bind { bindings, .. } = hir.stmt(id) {
                for &binding in hir.expr_list(*bindings) {
                    let name = match hir.expr(binding) {
                        ExprData::Assign { target, .. } => *target,
                        _ => binding,
                    };
                    if let ExprData::Variable { name, range } = hir.expr(name) {
                        note(name, *range);
                        elsewhere.insert(name.clone());
                    }
                }
            }
        });
        this.bound_elsewhere = elsewhere;
        for &id in hir.param_list(scope.params()) {
            let param = hir.param(id);
            if param.by_reference {
                if !this.outside.contains(&param.name) {
                    this.parameters.insert(param.name.clone());
                }
                this.outside.insert(param.name.clone());
            }
        }
        this
    }
}
