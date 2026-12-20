//! The guards recorded while the facts are derived: an `if`'s condition, a `switch` arm, a short-
//! circuit operand.

use super::*;

impl BodyFacts {
    /// The guards `walk::visit_guarding_ifs` emits, in its order, each with the span it holds over.
    pub(super) fn if_guards(hir: &FileHir, one: &mut OneBody, statements: IdSlice<StmtId>) {
        for &id in hir.stmt_list(statements) {
            match hir.stmt(id) {
                StmtData::If {
                    condition,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    if let Some(over) = branch_range(hir, *then_branch) {
                        one.if_guards.push(Guard {
                            holds_from: None,
                            voided_by_writes_in: None,
                            condition: *condition,
                            against: None,
                            over,
                            positive: true,
                        });
                        Self::if_guards(hir, one, *then_branch);
                    }
                    if let Some(over) = branch_range(hir, *else_branch) {
                        one.if_guards.push(Guard {
                            holds_from: None,
                            voided_by_writes_in: None,
                            condition: *condition,
                            against: None,
                            over,
                            positive: false,
                        });
                    }
                    Self::if_guards(hir, one, *else_branch);
                }
                StmtData::While {
                    condition,
                    body,
                    tested_first: true,
                    ..
                } => {
                    if let Some(over) = branch_range(hir, *body) {
                        one.if_guards.push(Guard {
                            holds_from: None,
                            voided_by_writes_in: None,
                            condition: *condition,
                            against: None,
                            over,
                            positive: true,
                        });
                    }
                    Self::if_guards(hir, one, *body);
                }
                StmtData::For {
                    conditions,
                    step,
                    body,
                    ..
                } => {
                    let body_range = branch_range(hir, *body);
                    if let Some(&last) = hir.expr_list(*conditions).last()
                        && let Some(over) = body_range
                    {
                        one.if_guards.push(Guard {
                            holds_from: Some(over.start()),
                            voided_by_writes_in: None,
                            condition: last,
                            against: None,
                            over,
                            positive: true,
                        });
                    }
                    // The step runs after the body, with the condition having held at its start.
                    if let Some(&last) = hir.expr_list(*conditions).last()
                        && let Some(over) = expression_range(hir, *step)
                    {
                        one.if_guards.push(Guard {
                            holds_from: Some(over.start()),
                            // An empty body writes nothing, and the step's own writes are what
                            // the condition is tested on next.
                            voided_by_writes_in: body_range,
                            condition: last,
                            against: None,
                            over,
                            positive: true,
                        });
                    }
                    Self::if_guards(hir, one, *body);
                }
                StmtData::Foreach { body, .. }
                | StmtData::While { body, .. }
                | StmtData::Block { body, .. } => Self::if_guards(hir, one, *body),
                StmtData::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    Self::if_guards(hir, one, *body);
                    Self::if_guards(hir, one, *finally);
                    for &catch in hir.catch_list(*catches) {
                        Self::if_guards(hir, one, hir.catch(catch).body);
                    }
                }
                StmtData::Switch { subject, cases, .. } => {
                    let list = hir.switch_case_list(*cases);
                    for (index, &case) in list.iter().enumerate() {
                        one.if_guards
                            .extend(Self::switch_guards(hir, *subject, list, index));
                        Self::if_guards(hir, one, hir.switch_case(case).body);
                    }
                }
                StmtData::Expr { .. }
                | StmtData::Return { .. }
                | StmtData::Leave { .. }
                | StmtData::Annotation { .. }
                | StmtData::Unmodelled { .. }
                | StmtData::Bind { .. } => {}
            }
        }
    }

    /// What reaching one arm of a `switch` proves: its own `case` matched, and every `case` written
    /// above it did not.
    ///
    /// Only for an arm control reaches by matching -- the first, or one below an arm that leaves by
    /// its own syntax (`break` included, which ends the switch rather than falling into the next
    /// arm). An arm the one above falls into is reached by that arm's match too, and its own `case`
    /// proves nothing there. PHP tests every `case` in order before it takes `default`, wherever
    /// `default` is written, so a `default` arm reached that way has every other `case` failed.
    ///
    /// `switch (true)` is an `if`/`elseif` chain written as a statement, as `match (true)` is one
    /// written as an expression: each `case` is a condition, read as one. Any other subject is
    /// compared with each value by `==`, which the guard carries as `against` since no comparison
    /// is written -- `switch ($x::class) { case Foo::class: }` is `$x::class == Foo::class`.
    pub(crate) fn switch_guards(
        hir: &FileHir,
        subject: ExprId,
        list: &[phrost_hir::SwitchCaseId],
        index: usize,
    ) -> Vec<Guard> {
        let case = hir.switch_case(list[index]);
        let Some(over) = branch_range(hir, case.body) else {
            return Vec::new();
        };
        let reached_by_matching = index == 0
            || leaves(hir, hir.switch_case(list[index - 1]).body, true, &|_, _| {
                false
            });
        if !reached_by_matching {
            return Vec::new();
        }
        let matched = literal_bool(hir, subject);
        let guard = |condition: ExprId, positive: bool| match matched {
            Some(matched) => Guard {
                holds_from: None,
                voided_by_writes_in: None,
                condition,
                against: None,
                over,
                positive: positive == matched,
            },
            None => Guard {
                holds_from: None,
                voided_by_writes_in: None,
                condition: subject,
                against: Some(condition),
                over,
                positive,
            },
        };
        let conditions = |other: phrost_hir::SwitchCaseId| {
            hir.expr_list(hir.switch_case(other).conditions).to_vec()
        };
        let mut guards: Vec<Guard> = match case.is_default {
            true => list
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .flat_map(|(_, &other)| conditions(other))
                .map(|condition| guard(condition, false))
                .collect(),
            false => list[..index]
                .iter()
                .flat_map(|&other| conditions(other))
                .map(|condition| guard(condition, false))
                .collect(),
        };
        // An arm two `case` labels lead into proves only that one of them matched, which no single
        // guard says. A `default` beside labels of its own is reached either way.
        if let ([only], false) = (hir.expr_list(case.conditions), case.is_default) {
            guards.push(guard(*only, true));
        }
        guards
    }

    /// The guards `walk::visit_guarding_operands` emits, in its order.
    pub(super) fn operand_guards(hir: &FileHir, one: &mut OneBody, statements: IdSlice<StmtId>) {
        crate::walk::visit_statements(hir, statements, &mut |hir, expr| match hir.expr(expr) {
            ExprData::Logical {
                operator,
                left,
                right,
                ..
            } => one.operand_guards.push(Guard {
                holds_from: None,
                voided_by_writes_in: None,
                condition: *left,
                against: None,
                over: hir.expr(*right).range(),
                positive: matches!(operator, LogicalOp::And),
            }),
            ExprData::Conditional {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                if let Some(then_branch) = then_branch {
                    one.operand_guards.push(Guard {
                        holds_from: None,
                        voided_by_writes_in: None,
                        condition: *condition,
                        against: None,
                        over: hir.expr(*then_branch).range(),
                        positive: true,
                    });
                }
                one.operand_guards.push(Guard {
                    holds_from: None,
                    voided_by_writes_in: None,
                    condition: *condition,
                    against: None,
                    over: hir.expr(*else_branch).range(),
                    positive: false,
                });
            }
            // `match (true) { $x !== null => ..., default => ... }` is an `if`/`elseif` chain
            // written as an expression, and it is how a modern codebase writes one. Anywhere else
            // the arms compare *values* -- see `match_value_guards`.
            //
            // An arm holds when its own condition matched the subject and every earlier one did
            // not, which is exactly the `elseif` rule -- so both halves are emitted, and the
            // earlier ones with the opposite polarity. An arm listing two conditions proves
            // nothing of its own, because either may be the one that matched; it still proves both
            // failed for the arms below it.
            ExprData::Match { subject, arms, .. } => {
                let Some(matched) = literal_bool(hir, *subject) else {
                    Self::match_value_guards(hir, one, *subject, *arms);
                    return;
                };
                let list = hir.match_arm_list(*arms);
                for (index, &arm) in list.iter().enumerate() {
                    let over = hir.expr(hir.match_arm(arm).body).range();
                    // The earlier arms failed before this arm's *conditions* were evaluated, not
                    // only before its body ran -- and a guard's proof reads the subject where its
                    // condition is written. Covering only the bodies, `match (true) { is_null($k)
                    // => ..., is_array($k) => ..., default => strlen($k) }` proved the default arm
                    // from `is_array` read at its own condition, where the `is_null` above it was
                    // not in effect, and the null came back.
                    let reached = hir
                        .expr_list(hir.match_arm(arm).conditions)
                        .first()
                        .map_or(over, |&first| {
                            TextRange::new(hir.expr(first).range().start(), over.end())
                        });
                    for &earlier in &list[..index] {
                        for &condition in hir.expr_list(hir.match_arm(earlier).conditions) {
                            one.operand_guards.push(Guard {
                                holds_from: None,
                                voided_by_writes_in: None,
                                condition,
                                against: None,
                                over: reached,
                                positive: !matched,
                            });
                        }
                    }
                    if let [only] = hir.expr_list(hir.match_arm(arm).conditions) {
                        one.operand_guards.push(Guard {
                            holds_from: None,
                            voided_by_writes_in: None,
                            condition: *only,
                            against: None,
                            over,
                            positive: matched,
                        });
                    }
                }
            }
            _ => {}
        });
    }

    /// What reaching an arm of `match ($route) { 'sea', 'road' => ..., default => ... }` proves:
    /// the subject is identical to the arm's one value, and to none of the values tested before it
    /// -- every other arm's, for `default`, which PHP takes only once all of them failed. Carried as
    /// a comparison against each value, as a `switch` arm is: `==` is what the guard reads, and an
    /// identity that held or failed proves at least what the loose comparison would.
    ///
    /// Bounded, since every arm repeats every value above it: a match over more values than
    /// [`MATCH_VALUES`] proves only what each arm's own value says.
    fn match_value_guards(
        hir: &FileHir,
        one: &mut OneBody,
        subject: ExprId,
        arms: IdSlice<phrost_hir::MatchArmId>,
    ) {
        let list = hir.match_arm_list(arms);
        let values: usize = list
            .iter()
            .map(|&arm| hir.expr_list(hir.match_arm(arm).conditions).len())
            .sum();
        for (index, &arm) in list.iter().enumerate() {
            let data = hir.match_arm(arm);
            let over = hir.expr(data.body).range();
            // From the arm's first value, where the earlier ones are already known to have failed --
            // see the `match (true)` reading above for why the body alone is too late.
            let reached = hir
                .expr_list(data.conditions)
                .first()
                .map_or(over, |&first| {
                    TextRange::new(hir.expr(first).range().start(), over.end())
                });
            let guard = |against: ExprId, positive: bool, over: TextRange| Guard {
                holds_from: None,
                voided_by_writes_in: None,
                condition: subject,
                against: Some(against),
                over,
                positive,
            };
            if values <= MATCH_VALUES {
                let failed = match data.conditions.is_empty() {
                    true => list
                        .iter()
                        .filter(|&&other| other != arm)
                        .copied()
                        .collect(),
                    false => list[..index].to_vec(),
                };
                for other in failed {
                    for &value in hir.expr_list(hir.match_arm(other).conditions) {
                        one.operand_guards.push(guard(value, false, reached));
                    }
                }
            }
            if let [only] = hir.expr_list(data.conditions) {
                one.operand_guards.push(guard(*only, true, over));
            }
        }
    }
}

/// How many values a `match` may test before its arms stop proving the earlier ones failed: each
/// arm repeats every value above it, so the guards grow with the square of the count.
const MATCH_VALUES: usize = 16;
