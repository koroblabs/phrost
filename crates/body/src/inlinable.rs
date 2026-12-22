//! What a method's body has to be like for its code to stand where a call to it did.
//!
//! The other direction of [`detachable`](crate::detachable), and it asks less: the body is whole,
//! so nothing has to be found out about paths into it. What matters is how it hands its value back,
//! which names it brings along, and that none of them is read before it is written -- in a function
//! of its own a local starts out unset, and where the call was it may not.

use lspkit_arena::IdSlice;
use phrost_hir::{
    BodyId, ExprId, FileHir, StmtId,
    body::{AssignOp, BindKind, ExprData, StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange, TextSize};

use crate::{
    detachable::jumps_about,
    occurrences::{Occurrence, OccurrenceKind, hides_variables, in_scope},
    scope::Scope,
    walk::{leaves, statement_bodies, visit_catches, visit_every_statement, visit_statements},
};

/// See the module docs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InlinableBody {
    pub returns: InlinedReturns,
    /// Each parameter's uses, its own declaration left out, in the order they are declared.
    pub parameters: Vec<ParameterUse>,
    /// Every other variable, `$this` aside, with everywhere it is written.
    pub locals: Vec<(Name, Vec<Occurrence>)>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParameterUse {
    pub uses: Vec<Occurrence>,
    /// Whether the body may change what the caller's own variable holds, or be told of a change:
    /// written, unset, walked by reference.
    pub is_changed: bool,
}

/// How the body hands its value back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum InlinedReturns {
    /// It never says `return`.
    Never,
    /// Once, as its last statement. `alone` where that is the whole of it.
    Last {
        statement: TextRange,
        value: ExprId,
        alone: bool,
    },
    /// In several places, and always with one of them.
    Anywhere(Vec<ExprId>),
}

/// The body `id` of a method, or `None` where its code means something only there.
///
/// `passed_by_reference` are the arguments in it that a call may write: `$found` in
/// `preg_match($pattern, $text, $found)`.
pub fn inlinable_body(
    hir: &FileHir,
    id: BodyId,
    passed_by_reference: &[TextRange],
) -> Option<InlinableBody> {
    let scope = Scope::every_scope(hir)
        .into_iter()
        .find(|scope| scope.body() == id)?;
    let statements = hir.body(id).statements;
    if hides_variables(hir, &scope) || jumps_about(hir, &scope) {
        return None;
    }

    let mut returns: Vec<(TextRange, Option<ExprId>)> = Vec::new();
    let mut changed: Vec<TextRange> = passed_by_reference.to_vec();
    let mut refused = false;
    visit_every_statement(hir, statements, &mut |hir, id| match hir.stmt(id) {
        StmtData::Return { value, range } => returns.push((*range, *value)),
        StmtData::Bind {
            kind: BindKind::Static | BindKind::Global,
            ..
        }
        | StmtData::Unmodelled {
            kind: UnmodelledKind::Declaration,
            ..
        } => refused = true,
        StmtData::Unmodelled {
            kind: UnmodelledKind::Unset,
            range,
            ..
        } => changed.push(*range),
        StmtData::Foreach { subject, value, .. }
            if matches!(hir.expr(*value), ExprData::Reference { .. }) =>
        {
            changed.push(hir.expr(*subject).range());
        }
        _ => {}
    });
    visit_statements(hir, statements, &mut |hir, expr| {
        if let ExprData::Reference { range, .. } = hir.expr(expr) {
            changed.push(*range);
        }
    });
    if refused {
        return None;
    }

    let list = hir.stmt_list(statements);
    let last = list.last().map(|&id| hir.stmt(id));
    let returns = match (returns.as_slice(), last) {
        ([], _) => InlinedReturns::Never,
        ([(at, Some(value))], Some(StmtData::Return { range, .. })) if at == range => {
            InlinedReturns::Last {
                statement: *at,
                value: *value,
                alone: list.len() == 1,
            }
        }
        // Falling off the end hands back a null no statement says.
        (several, _) if leaves(hir, statements, false, &|_, _| false) => {
            InlinedReturns::Anywhere(several.iter().filter_map(|(_, value)| *value).collect())
        }
        _ => return None,
    };

    let uses_of = |name: &Name, declared: Option<TextRange>| -> Vec<Occurrence> {
        in_scope(hir, &scope, name.as_str())
            .into_iter()
            .filter(|one| Some(one.range) != declared)
            .collect()
    };
    let mut parameters = Vec::new();
    let mut names: Vec<Name> = Vec::new();
    for &id in hir.param_list(scope.params()) {
        let param = hir.param(id);
        names.push(param.name.clone());
        let uses = uses_of(&param.name, Some(param.name_range));
        let is_changed = uses.iter().any(|one| {
            one.kind != OccurrenceKind::Read
                || changed.iter().any(|range| range.contains_range(one.range))
        });
        parameters.push(ParameterUse { uses, is_changed });
    }

    let mut locals: Vec<(Name, Vec<Occurrence>)> = Vec::new();
    let mut found: Vec<Name> = Vec::new();
    visit_statements(hir, statements, &mut |hir, expr| {
        if let ExprData::Variable { name, .. } = hir.expr(expr) {
            found.push(name.clone());
        }
    });
    visit_catches(hir, statements, &mut |hir, catch| {
        found.extend(hir.catch(catch).variable.clone());
    });
    for name in found {
        let known = name.as_str() == "this"
            || phrost_model::SUPERGLOBALS.contains(&name.as_str())
            || names.contains(&name);
        if known {
            continue;
        }
        names.push(name.clone());
        let uses = uses_of(&name, None);
        if !starts_written(hir, statements, &uses, passed_by_reference) {
            return None;
        }
        locals.push((name, uses));
    }
    Some(InlinableBody {
        returns,
        parameters,
        locals,
    })
}

/// Whether nothing reads the variable before the body has written it, whichever way it runs.
fn starts_written(
    hir: &FileHir,
    list: IdSlice<StmtId>,
    uses: &[Occurrence],
    filled: &[TextRange],
) -> bool {
    let (Some(first), Some(last)) = (uses.first(), uses.last()) else {
        return true;
    };
    let is_filled = filled.contains(&first.range);
    if first.kind != OccurrenceKind::Write && !is_filled {
        return false;
    }
    let (first, last) = (first.range, last.range.end());
    let ids = hir.stmt_list(list);
    let list_ends = ids
        .last()
        .map_or(TextSize::from(0), |&id| hir.stmt(id).range().end());
    let Some(data) = ids
        .iter()
        .map(|&id| hir.stmt(id))
        .find(|data| data.range().contains_range(first))
    else {
        return false;
    };
    let assigned = |expr: ExprId| match hir.expr(expr) {
        ExprData::Assign {
            operator: AssignOp::Plain,
            target,
            value,
            ..
        } => {
            let value = hir.expr(*value).range();
            is_replaced(hir, *target, first)
                && !uses.iter().any(|one| value.contains_range(one.range))
        }
        _ => false,
    };
    // Handed to a call to be filled, wherever in an expression that always runs.
    let fills = |expr: ExprId| {
        is_filled
            && hir.expr(expr).range().contains_range(first)
            && reached(hir, expr, first, &|_| true) < Reached::Sometimes
    };
    match data {
        StmtData::Expr { expr, .. }
        | StmtData::Return {
            value: Some(expr), ..
        } => (assigned(*expr) || fills(*expr)) && last <= list_ends,
        StmtData::If { condition, .. } if fills(*condition) => last <= list_ends,
        StmtData::For { init, .. } if hir.expr_list(*init).iter().any(|&expr| assigned(expr)) => {
            last <= list_ends
        }
        StmtData::Foreach {
            key, value, range, ..
        } if is_replaced(hir, *value, first)
            || key.is_some_and(|key| hir.expr(key).range().contains_range(first)) =>
        {
            last <= range.end()
        }
        StmtData::Try { catches, .. }
            if hir.catch_list(*catches).iter().any(|&id| {
                let catch = hir.catch(id);
                catch.variable_range == Some(first) && last <= catch.range.end()
            }) =>
        {
            true
        }
        data => statement_bodies(hir, data)
            .into_iter()
            .any(|inner| starts_written(hir, inner, uses, filled) && holds(hir, inner, first)),
    }
}

/// Whether a target gives the variable at `at` a value whatever it held: `$row['a'] = 1` adds to
/// what is there.
fn is_replaced(hir: &FileHir, target: ExprId, at: TextRange) -> bool {
    match hir.expr(target) {
        ExprData::Variable { range, .. } => *range == at,
        ExprData::ArrayElement { value, .. } | ExprData::Reference { value, .. } => {
            is_replaced(hir, *value, at)
        }
        ExprData::ArrayLiteral { elements, .. } => hir
            .expr_list(*elements)
            .iter()
            .any(|&element| is_replaced(hir, element, at)),
        _ => false,
    }
}

fn holds(hir: &FileHir, list: IdSlice<StmtId>, at: TextRange) -> bool {
    hir.stmt_list(list)
        .iter()
        .any(|&id| hir.stmt(id).range().contains_range(at))
}

/// Every variable written in `range`, whichever function or closure inside it owns the name.
pub fn variables_written_in(hir: &FileHir, range: TextRange) -> Vec<(Name, TextRange)> {
    let mut found = Vec::new();
    for scope in Scope::every_scope(hir) {
        for &id in hir.param_list(scope.params()) {
            let param = hir.param(id);
            found.push((param.name.clone(), param.name_range));
        }
        let statements = hir.body(scope.body()).statements;
        visit_statements(hir, statements, &mut |hir, expr| {
            if let ExprData::Variable { name, range } = hir.expr(expr) {
                found.push((name.clone(), *range));
            }
        });
        visit_catches(hir, statements, &mut |hir, catch| {
            let catch = hir.catch(catch);
            found.extend(catch.variable.clone().zip(catch.variable_range));
        });
    }
    found.retain(|(_, at)| range.contains_range(*at));
    found
}

/// The statement a call is the whole of, apart from what is done with its value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WholeStatement {
    pub range: TextRange,
    pub takes: ValueTaken,
    /// Whether a `try` around it could show how far the call got.
    pub is_tried: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ValueTaken {
    Dropped,
    Returned,
    /// `$total = $this->total();`, by its target.
    Assigned(ExprId),
}

/// The statement `call` is the whole of, by the call's own range.
pub fn statement_of_call(hir: &FileHir, call: TextRange) -> Option<WholeStatement> {
    let is_it = |expr: ExprId| hir.expr(expr).range() == call;
    let mut found = None;
    let mut is_tried = false;
    for scope in Scope::every_scope(hir) {
        let statements = hir.body(scope.body()).statements;
        visit_every_statement(hir, statements, &mut |hir, id| match hir.stmt(id) {
            StmtData::Try { range, .. } => is_tried |= range.contains_range(call),
            StmtData::Expr { expr, range } => match hir.expr(*expr) {
                _ if is_it(*expr) => found = Some((*range, ValueTaken::Dropped)),
                ExprData::Assign {
                    operator: AssignOp::Plain,
                    target,
                    value,
                    ..
                } if is_it(*value) => found = Some((*range, ValueTaken::Assigned(*target))),
                _ => {}
            },
            StmtData::Return {
                value: Some(value),
                range,
            } if is_it(*value) => found = Some((*range, ValueTaken::Returned)),
            _ => {}
        });
    }
    found.map(|(range, takes)| WholeStatement {
        range,
        takes,
        is_tried,
    })
}

/// The call whose callee is named at `callee`.
pub fn call_named_at(hir: &FileHir, callee: TextRange) -> Option<ExprId> {
    hir.expressions()
        .find(|(_, data)| match data {
            ExprData::MethodCall { name_range, .. } | ExprData::StaticCall { name_range, .. } => {
                *name_range == callee
            }
            ExprData::FunctionCall { name, .. } => hir.name_ref(*name).range == callee,
            _ => false,
        })
        .map(|(id, _)| id)
}

/// Whether evaluating the expression reads nothing but local variables: the same whenever it runs,
/// for as long as nobody writes those.
pub fn reads_only_locals(hir: &FileHir, expr: ExprId) -> bool {
    let mut only = true;
    crate::walk::visit_expression(hir, expr, &mut |hir, id| {
        only &= !matches!(
            hir.expr(id),
            ExprData::PropertyAccess { .. }
                | ExprData::StaticPropertyAccess { .. }
                | ExprData::Index { .. }
                | ExprData::Closure { .. }
                | ExprData::IndirectVariable { .. }
        );
    });
    only
}

/// Whether `foreach` walks the value written at `subject` by reference.
pub fn is_walked_by_reference(hir: &FileHir, at: TextRange) -> bool {
    let mut found = false;
    for scope in Scope::every_scope(hir) {
        visit_every_statement(hir, hir.body(scope.body()).statements, &mut |hir, id| {
            if let StmtData::Foreach { subject, value, .. } = hir.stmt(id) {
                found |= hir.expr(*subject).range() == at
                    && matches!(hir.expr(*value), ExprData::Reference { .. });
            }
        });
    }
    found
}

/// Whether the file calls a method by a name it works out as it runs.
pub fn calls_a_computed_name(hir: &FileHir) -> bool {
    hir.expressions().any(|(_, data)| {
        matches!(
            data,
            ExprData::MethodCall { name: None, .. }
                | ExprData::StaticCall { name: None, .. }
                | ExprData::CallableMember { name: None, .. }
        )
    })
}

/// Where `at`, a use inside `within`, stands in the order things are evaluated.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Reached {
    /// First of anything that could tell, and always.
    First,
    /// Always, after a property or an element was read and nothing was called.
    AfterReads,
    /// Only on some paths, though nothing before it does anything.
    Sometimes,
    /// After something that may have changed what it says, or in a closure run who knows when.
    Late,
}

/// See [`Reached`]. `is_harmless` says whether a call can change nothing but what it is given.
pub fn reached(
    hir: &FileHir,
    within: ExprId,
    at: TextRange,
    is_harmless: &dyn Fn(ExprId) -> bool,
) -> Reached {
    let mut found = Reached::First;
    crate::walk::visit_expression(hir, within, &mut |hir, id| {
        let data = hir.expr(id);
        let is_around = data.range().contains_range(at);
        let first_of = |part: ExprId| hir.expr(part).range().contains_range(at);
        let one = match data {
            ExprData::Closure { .. } if is_around => Reached::Late,
            ExprData::Logical { left, .. } | ExprData::Coalesce { left, .. }
                if is_around && !first_of(*left) =>
            {
                Reached::Sometimes
            }
            ExprData::Conditional { condition, .. } if is_around && !first_of(*condition) => {
                Reached::Sometimes
            }
            ExprData::Match { subject, .. } if is_around && !first_of(*subject) => {
                Reached::Sometimes
            }
            ExprData::MethodCall { nullsafe: true, .. }
            | ExprData::PropertyAccess { nullsafe: true, .. }
                if is_around =>
            {
                Reached::Sometimes
            }
            ExprData::Assign { .. }
            | ExprData::CompoundAssign { .. }
            | ExprData::Include { .. }
            | ExprData::New { .. }
            | ExprData::MethodCall { .. }
            | ExprData::StaticCall { .. }
            | ExprData::FunctionCall { .. }
            | ExprData::IndirectCall { .. }
                if data.range().end() <= at.start() && !is_harmless(id) =>
            {
                Reached::Late
            }
            ExprData::PropertyAccess { .. } | ExprData::StaticPropertyAccess { .. }
                if data.range().end() <= at.start() =>
            {
                Reached::AfterReads
            }
            _ => Reached::First,
        };
        found = found.max(one);
    });
    found
}
