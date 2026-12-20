//! How a statement uses a collector -- a local an array is built up in -- which decides whether
//! its emptiness proves anything.

use super::*;

/// How a statement uses a collector, which is what decides whether its emptiness proves anything.
pub(crate) enum Collecting {
    /// Not mentioned in it.
    Elsewhere,
    /// Appended to by a direct statement of the arm of an `if` whose condition this is. An empty
    /// collector therefore rules that condition out.
    Under(ExprId),
    /// Appended to somewhere this reader cannot attribute to one condition -- inside a nested `if`,
    /// inside a loop, or unconditionally. An empty collector rules *something* out and nothing here
    /// can say what, which loses a claim and invalidates none: what the other appends prove is
    /// still that they did not run.
    Elsewhen,
    /// Assigned as a whole, which voids every claim made above it and none below. Whatever it was
    /// given may be non-empty, and an empty collector at the guard says only that it is empty
    /// *there* -- so an append after this one still proves its condition false.
    Replaced,
    /// Mentioned in a way this reader cannot account for -- read, taken from, passed on.
    Unaccounted,
}

/// Which of the five `statement` is, for the local called `collector`.
pub(crate) fn collecting(hir: &FileHir, statement: StmtId, collector: &str) -> Collecting {
    // Every occurrence in the statement, nested statements included, against the ones that are an
    // append's own target. Equal means each occurrence *is* an append: the base variable of one is
    // the only mention it makes, so anything else the statement does with the collector shows up
    // here as a mention with no append to pair with.
    let mentions = mentions_of(hir, statement, collector);
    if mentions == 0 {
        return Collecting::Elsewhere;
    }
    if appends_anywhere(hir, statement, collector) != mentions {
        return match hir.stmt(statement) {
            StmtData::Expr { expr, .. } if mentions == 1 && replaces(hir, *expr, collector) => {
                Collecting::Replaced
            }
            _ => Collecting::Unaccounted,
        };
    }

    // One direct append in the arm is enough to make the condition the whole reason: if it held,
    // that statement ran, and the collector is not empty. Others nested deeper inside the same arm
    // are then beside the point rather than a problem.
    match hir.stmt(statement) {
        StmtData::If {
            condition,
            then_branch,
            ..
        } if appended_directly(hir, *then_branch, collector) > 0 => Collecting::Under(*condition),
        _ => Collecting::Elsewhen,
    }
}

/// How many times anything in `statement` appends to `collector`.
fn appends_anywhere(hir: &FileHir, statement: StmtId, collector: &str) -> usize {
    let mut count = 0;
    crate::walk::visit_one_statement(hir, statement, &mut |hir, expr| {
        if let ExprData::Assign { target, .. } = hir.expr(expr)
            && appends_to(hir, *target, collector)
        {
            count += 1;
        }
    });
    count
}

/// Whether an assignment target is `$collector[]`.
fn appends_to(hir: &FileHir, target: ExprId, collector: &str) -> bool {
    matches!(
        hir.expr(target),
        ExprData::Index { base, index: None, .. } if local_named(hir, *base) == Some(collector)
    )
}

/// How many times `collector` is named anywhere in `statement`.
fn mentions_of(hir: &FileHir, statement: StmtId, collector: &str) -> usize {
    let mut count = 0;
    crate::walk::visit_one_statement(hir, statement, &mut |hir, expr| {
        if let ExprData::Variable { name, .. } = hir.expr(expr)
            && name.as_str() == collector
        {
            count += 1;
        }
    });
    count
}

/// How many direct statements of `branch` append to `collector`.
///
/// Direct, because a nested one is guarded by something this reader is not looking at: what an empty
/// collector then rules out is the pair of conditions and not the arm's own.
fn appended_directly(
    hir: &FileHir,
    branch: lspkit_arena::IdSlice<StmtId>,
    collector: &str,
) -> usize {
    hir.stmt_list(branch)
        .iter()
        .filter(|&&statement| {
            let StmtData::Expr { expr, .. } = hir.stmt(statement) else {
                return false;
            };
            let ExprData::Assign { target, .. } = hir.expr(*expr) else {
                return false;
            };
            appends_to(hir, *target, collector)
        })
        .count()
}

/// Whether the expression assigns the whole of `collector`.
///
/// What is assigned does not matter, and that is the point: if it left the collector holding
/// something the guard leaves and nothing below it runs, so an append written after this one still
/// proves its own condition false. Only the claims made *above* it are lost.
fn replaces(hir: &FileHir, expr: ExprId, collector: &str) -> bool {
    let ExprData::Assign { target, .. } = hir.expr(expr) else {
        return false;
    };
    local_named(hir, *target) == Some(collector)
}

/// The name of the local a condition tests for holding anything, where it tests one.
///
/// The four spellings of "this collector has something in it". `empty`, `count` and truthiness are
/// falsehood tests rather than emptiness tests, which for an array is the same question -- and it is
/// an array, because the rule this serves needs an append on it.
///
/// `count($errors) > 0` is **not** here: lowering turns a count against zero into the emptiness test
/// `NullTest` already is, and a count against any other number is not one -- reading `> 3` as an
/// emptiness test would claim the appends did not run where three of them did.
pub(crate) fn a_non_empty_test(hir: &FileHir, condition: ExprId) -> Option<&str> {
    match hir.expr(condition) {
        ExprData::Comparison {
            operator,
            left,
            right,
            ..
        } => holds_something(hir, *operator, *left, *right),
        // `!empty($errors)`. The negation is the `Not` around it, so this arm is the affirmative
        // spelling of the test and the emptiness is what the *other* branch has.
        ExprData::Not { value, .. } => match hir.expr(*value) {
            ExprData::NullTest {
                value,
                kind: NullTestKind::Empty,
                ..
            } => local_named(hir, *value),
            _ => None,
        },
        ExprData::Variable { name, .. } => Some(name.as_str()),
        // `if (count($errors))`, which is the same falsehood test written through a call.
        ExprData::FunctionCall { .. } => counted(hir, condition),
        _ => None,
    }
}

/// `$errors !== []`, and the way round it can be written.
fn holds_something(
    hir: &FileHir,
    operator: CompareOp,
    left: ExprId,
    right: ExprId,
) -> Option<&str> {
    // `!==` and `!=` are symmetric, so both orders are the one test -- and the reversed order is how
    // a codebase that writes Yoda comparisons writes every one of them.
    if !matches!(operator, CompareOp::NotIdentical | CompareOp::NotEqual) {
        return None;
    }
    [(left, right), (right, left)]
        .into_iter()
        .find_map(|(value, against)| {
            is_an_empty_array(hir, against)
                .then(|| local_named(hir, value))
                .flatten()
        })
}

/// The local `count($errors)` counts, where the expression is that call.
fn counted(hir: &FileHir, expr: ExprId) -> Option<&str> {
    let ExprData::FunctionCall { name, args, .. } = hir.expr(expr) else {
        return None;
    };
    let called = hir.name_ref(*name).path.as_str();
    if !called.eq_ignore_ascii_case("count") && !called.eq_ignore_ascii_case("sizeof") {
        return None;
    }
    let [only] = hir.expr_list(*args) else {
        return None;
    };
    local_named(hir, argument_value(hir, *only))
}

/// The value an argument passes, which a named argument wraps.
fn argument_value(hir: &FileHir, expr: ExprId) -> ExprId {
    match hir.expr(expr) {
        ExprData::Argument { value, .. } => *value,
        _ => expr,
    }
}

/// The name of a plain local, where the expression is one.
fn local_named(hir: &FileHir, expr: ExprId) -> Option<&str> {
    match hir.expr(expr) {
        ExprData::Variable { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

/// Whether the expression is the literal `[]`.
pub(crate) fn is_an_empty_array(hir: &FileHir, expr: ExprId) -> bool {
    matches!(hir.expr(expr), ExprData::ArrayLiteral { elements, .. } if hir.expr_list(*elements).is_empty())
}
