//! The walk over one expression while the facts are derived: the writes, calls and branches it
//! holds.

use super::*;

impl BodyFacts {
    /// One statement's expression tree: its branches become nodes as `reach::record_branches`
    /// would classify them, and every assignment in it becomes a write site.
    pub(super) fn expression(
        &mut self,
        hir: &FileHir,
        one: &mut OneBody,
        expr: ExprId,
        chain: &[usize],
    ) {
        // Recorded first and turned into nodes after, because the visitor cannot borrow `self`.
        // A branch is recorded when its parent is visited, before anything inside it, so by the
        // time an assignment is seen every branch enclosing it is in the list.
        let mut spans: Vec<(TextRange, TextRange, bool)> = Vec::new();
        let mut sites: Vec<(ExprId, TextRange, Option<Name>, Vec<usize>)> = Vec::new();
        let mut calls: Vec<(ExprId, TextRange, Option<Name>, Vec<usize>)> = Vec::new();
        let mut filled: Vec<(ExprId, TextRange, Option<Name>, Vec<usize>)> = Vec::new();
        let mut handed: Vec<(ExprId, TextRange, Option<Name>, Vec<usize>)> = Vec::new();
        let mut unseen: Vec<Name> = Vec::new();
        let mut emptied: Vec<Name> = Vec::new();
        visit_expression(hir, expr, &mut |hir, id| {
            let whole = hir.expr(id).range();
            match hir.expr(id) {
                ExprData::Reference { value, .. } => unseen.extend(write_root(hir, *value)),
                ExprData::Assign { target, .. }
                    if matches!(hir.expr(*target), ExprData::ArrayLiteral { .. }) =>
                {
                    visit_expression(hir, *target, &mut |hir, inner| {
                        if let ExprData::Index { base, .. } = hir.expr(inner) {
                            unseen.extend(write_root(hir, *base));
                        }
                    });
                }
                ExprData::Assign { target, value, .. } => {
                    // Through a chain: `$query = $hosts = [];` empties both.
                    let mut value = *value;
                    while let ExprData::Assign { value: inner, .. } = hir.expr(value) {
                        value = *inner;
                    }
                    if matches!(
                        hir.expr(value),
                        ExprData::ArrayLiteral { elements, .. } if elements.is_empty()
                    ) {
                        emptied.extend(write_root(hir, *target));
                    }
                }
                _ => {}
            }
            if let ExprData::MethodCall { args, .. }
            | ExprData::StaticCall { args, .. }
            | ExprData::FunctionCall { args, .. }
            | ExprData::New { args, .. } = hir.expr(id)
            {
                for &argument in hir.expr_list(*args) {
                    let value = match hir.expr(argument) {
                        ExprData::Argument {
                            value,
                            spread: false,
                            ..
                        } => *value,
                        ExprData::Argument { .. } => continue,
                        _ => argument,
                    };
                    // Only a name already emptied above: a call before `$x = []` fills nothing
                    // the literal says, and every other argument is a chain cloned for nothing --
                    // which, for every variable handed to every call, measured as a full point of
                    // a whole-project check.
                    let root = match hir.expr(value) {
                        ExprData::Variable { name, .. } => name,
                        _ => continue,
                    };
                    let known = |names: &[Name]| names.iter().any(|known| known == root);
                    let emptied_above = known(&emptied)
                        || one.emptied.iter().any(|known| &**known == root.as_str());
                    if emptied_above {
                        let inside = spans
                            .iter()
                            .enumerate()
                            .filter(|(_, (span, _, _))| span.contains_range(whole))
                            .map(|(index, _)| index)
                            .collect();
                        handed.push((value, whole, write_root(hir, value), inside));
                    }
                }
            }
            match hir.expr(id) {
                ExprData::Match { arms, .. } => {
                    for &arm in hir.match_arm_list(*arms) {
                        spans.push((hir.expr(hir.match_arm(arm).body).range(), whole, true));
                    }
                }
                ExprData::Conditional {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    if let Some(then_branch) = then_branch {
                        spans.push((hir.expr(*then_branch).range(), whole, true));
                    }
                    spans.push((hir.expr(*else_branch).range(), whole, true));
                }
                ExprData::Coalesce { right, .. } | ExprData::Logical { right, .. } => {
                    spans.push((hir.expr(*right).range(), whole, false));
                }
                // A compound assignment writes too, and says what it wrote when its operator does:
                // `$n .= 'x'` is a string and `$flags &= $mask` an int, whatever they held before.
                // So does `$i++`, which writes the step: left out, `$n = 0; $n++;` read as the `0`.
                ExprData::Assign { target, range, .. }
                | ExprData::CompoundAssign {
                    target,
                    range,
                    produces: Some(_),
                    ..
                }
                | ExprData::CompoundAssign {
                    target,
                    range,
                    arithmetic: Some(_),
                    ..
                }
                | ExprData::CompoundAssign {
                    target,
                    range,
                    value: None,
                    ..
                } => {
                    let inside = spans
                        .iter()
                        .enumerate()
                        .filter(|(_, (span, _, _))| span.contains_range(*range))
                        .map(|(index, _)| index)
                        .collect();
                    sites.push((id, *range, write_root(hir, *target), inside));
                }
                ExprData::MethodCall {
                    receiver, range, ..
                } => {
                    let inside = spans
                        .iter()
                        .enumerate()
                        .filter(|(_, (span, _, _))| span.contains_range(*range))
                        .map(|(index, _)| index)
                        .collect();
                    calls.push((id, *range, write_root(hir, *receiver), inside));
                }
                ExprData::FunctionCall {
                    args,
                    written_back: Some((at, _)),
                    range,
                    ..
                } => {
                    let argument = hir.expr_list(*args).get(usize::from(*at)).map(|&argument| {
                        match hir.expr(argument) {
                            ExprData::Argument {
                                value,
                                spread: false,
                                ..
                            } => *value,
                            _ => argument,
                        }
                    });
                    if let Some(argument) = argument
                        && let ExprData::Variable { .. } = hir.expr(argument)
                    {
                        let inside = spans
                            .iter()
                            .enumerate()
                            .filter(|(_, (span, _, _))| span.contains_range(*range))
                            .map(|(index, _)| index)
                            .collect();
                        filled.push((argument, *range, write_root(hir, argument), inside));
                    }
                }
                _ => {}
            }
        });

        let first = self.nodes.len();
        for (range, construct, exclusive) in spans {
            self.push(Node::Branch {
                range,
                construct,
                exclusive,
                leaves: Leaving::Falls,
                // One expression holds no statement, so nothing in it breaks or returns.
                escapes: Leaving::Falls,
                stops: Leaving::Falls,
                // A branch inside one expression -- a ternary arm, the right of `??` or `&&`.
                // None of them repeats.
                repeats: false,
                again: None,
                runs_first: None,
            });
        }
        for (expr, range, root, inside) in sites {
            let chain = chain
                .iter()
                .copied()
                .chain(inside.into_iter().map(|index| first + index))
                .collect();
            one.writes.push(WriteSite {
                expr,
                range,
                root,
                chain,
            });
        }
        for (expr, range, root, inside) in calls {
            let chain = chain
                .iter()
                .copied()
                .chain(inside.into_iter().map(|index| first + index))
                .collect();
            one.method_calls.push(WriteSite {
                expr,
                range,
                root,
                chain,
            });
        }
        for (expr, range, root, inside) in filled {
            let chain = chain
                .iter()
                .copied()
                .chain(inside.into_iter().map(|index| first + index))
                .collect();
            one.written_back.push(WriteSite {
                expr,
                range,
                root,
                chain,
            });
        }
        one.written_unseen
            .extend(unseen.into_iter().map(|name| name.as_str().into()));
        one.emptied
            .extend(emptied.into_iter().map(|name| name.as_str().into()));
        for (expr, range, root, inside) in handed {
            let chain = chain
                .iter()
                .copied()
                .chain(inside.into_iter().map(|index| first + index))
                .collect();
            one.handed_over.push(WriteSite {
                expr,
                range,
                root,
                chain,
            });
        }
    }
}
