//! Whole statements a block could be written around.

use phrost_hir::{
    BodyId, FileHir, StmtId,
    body::{StmtData, UnmodelledKind},
};
use phrost_model::{Name, TextRange};

use crate::{
    detachable::Run,
    extractable::is_an_elseif,
    scope::{Scope, ScopeKind},
    walk::statement_bodies,
};

/// Neighbouring statements of one list, and what is around them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Wrappable {
    pub range: TextRange,
    pub body: BodyId,
    /// What the handlers around it have caught the exception as.
    pub caught_as: Vec<Name>,
}

/// The statements `at` covers whole, or the innermost one around a cursor.
///
/// `None` where one of them declares something: PHP declares a function at the top of a file before
/// the file runs, and one inside a block only when control gets there.
pub fn wrappable_at(hir: &FileHir, at: TextRange) -> Option<Wrappable> {
    // An arrow function has one expression and no place for a statement.
    let scope = Scope::chain_at(hir, at.start())
        .pop()
        .filter(|scope| !matches!(scope.kind(), ScopeKind::ArrowFunction))?;
    let list = hir.body(scope.body()).statements;
    let (statements, range) = match at.is_empty() {
        true => {
            let one = innermost(hir, hir.stmt_list(list), at)?;
            (vec![one], hir.stmt(one).range())
        }
        false => {
            let run = Run::at(hir, list, at)?;
            (run.statements.to_vec(), run.range)
        }
    };
    let declares = statements.iter().any(|&id| {
        matches!(
            hir.stmt(id),
            StmtData::Unmodelled {
                kind: UnmodelledKind::Declaration,
                ..
            }
        )
    });
    // A `/** @var */` on a line of its own is a comment, and a block around one holds nothing.
    let runs = statements
        .iter()
        .any(|&id| !matches!(hir.stmt(id), StmtData::Annotation { .. }));
    if declares || !runs {
        return None;
    }

    let mut caught_as = Vec::new();
    crate::walk::visit_every_statement(hir, list, &mut |hir, id| {
        if let StmtData::Try { catches, .. } = hir.stmt(id) {
            for &catch in hir.catch_list(*catches) {
                let catch = hir.catch(catch);
                if catch.range.contains_range(range) {
                    caught_as.extend(catch.variable.clone());
                }
            }
        }
    });
    Some(Wrappable {
        range,
        body: scope.body(),
        caught_as,
    })
}

fn innermost(hir: &FileHir, list: &[StmtId], at: TextRange) -> Option<StmtId> {
    let &id = list
        .iter()
        .find(|&&id| hir.stmt(id).range().contains_range(at))?;
    statement_bodies(hir, hir.stmt(id))
        .into_iter()
        .find_map(|inner| innermost(hir, hir.stmt_list(inner), at))
        .or_else(|| (!is_an_elseif(hir, id, hir.stmt(id).range())).then_some(id))
}
