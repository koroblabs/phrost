//! An `if` that could ask the opposite question.
//!
//! Three shapes, and each has one place for the other branch to come from: the `else` it has, the
//! statement after it, or the way out of a body nothing follows it in.

use lspkit_arena::IdSlice;
use phrost_hir::{
    BodyId, ExprId, FileHir, StmtId, TypeRefId,
    body::{ExprData, StmtData},
};
use phrost_model::{TextRange, TextSize};

use crate::{scope::Scope, walk::statement_bodies};

/// The `if` around a place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InvertibleIf {
    pub range: TextRange,
    pub condition: ExprId,
    /// Where the last statement of each branch ends. `None` for a branch that holds nothing, and
    /// for an `else` that is not there: only the text tells those two apart.
    pub then_ends: Option<TextSize>,
    pub else_ends: Option<TextSize>,
    /// What takes the place of an `else` that is not there.
    pub otherwise: Option<InsteadOfElse>,
}

/// What runs when an `if` without an `else` is not entered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InsteadOfElse {
    /// The body ends, which `return;` says. It ends here, and what is written up to there may be
    /// output that no statement stands for.
    Returns(TextSize),
    /// The loop goes round again, which `continue;` says, and here is where it ends.
    Continues(TextSize),
    /// One statement that leaves, after a branch that leaves as well: the two can trade places.
    Leaves(TextRange),
}

/// What is left to run after the last statement of a list.
#[derive(Clone, Copy)]
enum End {
    Body(TextSize),
    Loop(TextSize),
    More,
}

/// The innermost `if` around `at`.
pub fn invertible_at(hir: &FileHir, at: TextRange) -> Option<InvertibleIf> {
    let scope = Scope::chain_at(hir, at.start()).pop()?;
    let body = scope.body();
    // `return;` in a file is what an `include` of it answers, and in a function that promises a
    // value PHP does not compile it.
    let end = match hir.root_body() != Some(body) && may_return_nothing(hir, body) {
        true => End::Body(hir.body(body).range.end()),
        false => End::More,
    };
    within(hir, hir.body(body).statements, at, end)
}

fn within(hir: &FileHir, list: IdSlice<StmtId>, at: TextRange, end: End) -> Option<InvertibleIf> {
    let all = hir.stmt_list(list);
    let index = all
        .iter()
        .position(|&id| hir.stmt(id).range().contains_range(at))?;
    let end = match index + 1 == all.len() {
        true => end,
        false => End::More,
    };
    let data = hir.stmt(all[index]);
    let inside = match data {
        StmtData::If { .. } | StmtData::Block { .. } => end,
        StmtData::Foreach { .. } | StmtData::For { .. } | StmtData::While { .. } => {
            End::Loop(data.range().end())
        }
        _ => End::More,
    };
    if let Some(found) = statement_bodies(hir, data)
        .into_iter()
        .find_map(|inner| within(hir, inner, at, inside))
    {
        return Some(found);
    }
    let StmtData::If {
        condition,
        then_branch,
        else_branch,
        range,
    } = data
    else {
        return None;
    };
    let last = |list: IdSlice<StmtId>| hir.stmt_list(list).last().copied();
    let otherwise = match (end, &all[index + 1..]) {
        (End::Body(at), _) => Some(InsteadOfElse::Returns(at)),
        (End::Loop(at), _) => Some(InsteadOfElse::Continues(at)),
        (End::More, [after])
            if leaves(hir, *after) && last(*then_branch).is_some_and(|last| leaves(hir, last)) =>
        {
            Some(InsteadOfElse::Leaves(hir.stmt(*after).range()))
        }
        _ => None,
    };
    let ends = |list| last(list).map(|id| hir.stmt(id).range().end());
    Some(InvertibleIf {
        range: *range,
        condition: *condition,
        then_ends: ends(*then_branch),
        else_ends: ends(*else_branch),
        otherwise,
    })
}

/// Whether `id` is itself a way out, rather than something with one inside.
fn leaves(hir: &FileHir, id: StmtId) -> bool {
    match hir.stmt(id) {
        StmtData::Return { .. } | StmtData::Leave { .. } => true,
        StmtData::Expr { expr, .. } => matches!(hir.expr(*expr), ExprData::Throw { .. }),
        _ => false,
    }
}

/// Whether the function `body` belongs to may leave with nothing in its hand.
fn may_return_nothing(hir: &FileHir, body: BodyId) -> bool {
    let mut declared: Option<TypeRefId> = None;
    for (_, class) in hir.classes() {
        for &id in hir.member_list(class.members) {
            let member = hir.member(id);
            if member.body == Some(body) {
                declared = member.type_ref;
            }
            // `get` answers with the property's value, whatever the hook itself says.
            if hir
                .hook_list(member.hooks)
                .iter()
                .any(|&hook| hir.hook(hook).body == Some(body))
            {
                return false;
            }
        }
    }
    for (_, function) in hir.functions() {
        if function.body == Some(body) {
            declared = function.return_type;
        }
    }
    crate::visit_every_expression(hir, &mut |hir, expr| {
        if let ExprData::Closure {
            body: own,
            return_type,
            ..
        } = hir.expr(expr)
            && *own == body
        {
            declared = *return_type;
        }
    });
    declared
        .is_none_or(|ty| phrost_hir::render::render_type_ref(hir, ty).eq_ignore_ascii_case("void"))
}
