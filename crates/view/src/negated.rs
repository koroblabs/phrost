//! A condition, written so that it asks the opposite.
//!
//! `$a && $b !== null` becomes `!$a || $b === null` and not `!($a && $b !== null)`: the reason to
//! turn an `if` round is to read it more easily, and a negated bracket reads worse than what was
//! there. Edits over the condition's own text, so what nobody asked about -- line breaks, comments,
//! brackets -- stays as its author wrote it.
//!
//! # The tree is not the text
//!
//! `$x !== null`, `isset($a, $b)` and `count($rows) > 0` are each lowered as the test they amount to,
//! so an operator is only ever changed where the text has it. What is not recognised gets `!` in
//! front, in brackets where `!` binds tighter than it does.

use phrost_hir::{
    ExprId, FileHir,
    body::{ExprData, LogicalOp},
};
use phrost_model::{BuiltinTy, TextRange};

use crate::view::{FOLLOW_LIMIT, IndexView};

/// One condition being negated.
pub(crate) struct Negation<'a, 'v> {
    view: &'a IndexView<'v>,
    hir: &'a FileHir,
    text: &'a str,
    /// What replaces what, by offset.
    edits: Vec<(usize, usize, String)>,
}

impl<'a, 'v> Negation<'a, 'v> {
    /// The text of `around`, the inside of an `if (...)`, with `condition` in it negated.
    pub(crate) fn of(
        view: &'a IndexView<'v>,
        hir: &'a FileHir,
        text: &'a str,
        condition: ExprId,
        around: (usize, usize),
    ) -> Option<String> {
        let mut negation = Self {
            view,
            hir,
            text,
            edits: Vec::new(),
        };
        negation.negate(condition, true)?;
        let Self { mut edits, .. } = negation;
        // Two insertions at one place keep the order they were asked for in: outermost first.
        edits.sort_by_key(|&(from, to, _)| (from, to));
        let mut out = String::new();
        let mut at = around.0;
        for (from, to, written) in edits {
            out.push_str(text.get(at..from)?);
            out.push_str(&written);
            at = to;
        }
        out.push_str(text.get(at..around.1)?);
        Some(out)
    }

    /// `whole` is the condition itself, which the brackets of the `if` are around.
    fn negate(&mut self, expr: ExprId, whole: bool) -> Option<()> {
        let range = self.hir.expr(expr).range();
        match self.hir.expr(expr) {
            ExprData::Logical {
                operator,
                left,
                right,
                ..
            } => {
                let (left, right) = (*left, *right);
                let (from, to) = match operator {
                    LogicalOp::And => ("&&", "||"),
                    LogicalOp::Or => ("||", "&&"),
                };
                // `and` binds looser than anything around it, and `isset($a, $b)` has no operator.
                let Some(at) = self.operator_between(left, right, &[from]) else {
                    return self.refuse(expr, whole);
                };
                for side in [left, right] {
                    // An `&&` inside an `||` needs no brackets, and an `||` inside an `&&` does.
                    let loosened = *operator == LogicalOp::Or
                        && self.is_written_and(side)
                        && !self.is_bracketed(side, false);
                    let side_range = self.hir.expr(side).range();
                    if loosened {
                        self.insert(usize::from(side_range.start()), "(");
                    }
                    self.negate(side, false)?;
                    if loosened {
                        self.insert(usize::from(side_range.end()), ")");
                    }
                }
                self.edits.push((at.0, at.1, to.to_owned()));
                Some(())
            }
            ExprData::Not { value, .. } => {
                let value = *value;
                let inner = self.hir.expr(value).range();
                if inner != range {
                    return self.without_the_bang(range, value, whole);
                }
                // The other half of a test the tree has turned round: `!==`, or `isset`.
                self.flip(expr, whole)
            }
            ExprData::NullTest { .. } | ExprData::BoolTest { .. } | ExprData::Comparison { .. } => {
                self.flip(expr, whole)
            }
            _ => self.refuse(expr, whole),
        }
    }

    /// `!$a` as `$a`.
    fn without_the_bang(&mut self, range: TextRange, value: ExprId, whole: bool) -> Option<()> {
        let from = usize::from(range.start());
        if !self.text.get(from..)?.starts_with('!') {
            return None;
        }
        let inner = self.hir.expr(value).range();
        let between = self.text.get(from + 1..usize::from(inner.start()))?;
        let mut to = from + 1 + (between.len() - between.trim_start().len());
        // `!$row = $rows->next()` negates the assignment, and without the `!` the assignment
        // would swallow what follows it.
        let bare = matches!(self.hir.expr(value), ExprData::Assign { .. })
            && !self.is_bracketed(value, false);
        if whole && between.trim() == "(" {
            // `if (!($a && $b))`: the brackets of the `if` are enough.
            let end = usize::from(inner.end());
            let after = self.text.get(end..)?;
            let closes = end + (after.len() - after.trim_start().len());
            if self.text.get(closes..)?.starts_with(')') {
                to = usize::from(inner.start());
                self.edits.push((end, closes + 1, String::new()));
            }
        }
        self.edits.push((from, to, String::new()));
        if bare && !whole {
            self.insert(usize::from(inner.start()), "(");
            self.insert(usize::from(inner.end()), ")");
        }
        Some(())
    }

    /// The comparison `expr` is, with the opposite operator.
    fn flip(&mut self, expr: ExprId, whole: bool) -> Option<()> {
        const OPERATORS: [&str; 9] = ["===", "!==", "==", "!=", "<>", "<=", ">=", "<", ">"];
        let range = self.hir.expr(expr).range();
        let found = match self.hir.expr(expr) {
            ExprData::Comparison { left, right, .. } => {
                let (left, right) = (*left, *right);
                self.operator_between(left, right, &OPERATORS)
                    .map(|at| (at, self.is_int(left) && self.is_int(right)))
            }
            // A test the tree made of `count($rows) > 0`: a number against a number.
            _ => self.only_operator_in(range).map(|at| (at, true)),
        };
        let Some(((from, to), numbers)) = found else {
            return self.refuse(expr, whole);
        };
        let opposite = match &self.text[from..to] {
            "===" => "!==",
            "!==" => "===",
            "==" => "!=",
            "!=" | "<>" => "==",
            // Neither `$a < $b` nor `$a >= $b` is true of a `NAN`, or of two arrays with
            // different keys.
            _ if !numbers => return self.refuse(expr, whole),
            "<" => ">=",
            ">=" => "<",
            ">" => "<=",
            "<=" => ">",
            _ => return self.refuse(expr, whole),
        };
        self.edits.push((from, to, opposite.to_owned()));
        Some(())
    }

    /// `!` in front of it.
    fn refuse(&mut self, expr: ExprId, whole: bool) -> Option<()> {
        let range = self.hir.expr(expr).range();
        let (from, to) = (usize::from(range.start()), usize::from(range.end()));
        if self.binds_tighter(expr) {
            self.insert(from, "!");
        } else if self.is_bracketed(expr, whole) {
            let before = self.text.get(..from)?.trim_end();
            self.insert(before.len().checked_sub(1)?, "!");
        } else {
            self.insert(from, "!(");
            self.insert(to, ")");
        }
        Some(())
    }

    fn insert(&mut self, at: usize, written: &str) {
        self.edits.push((at, at, written.to_owned()));
    }

    /// Whether `!` in front of it negates all of it.
    fn binds_tighter(&self, expr: ExprId) -> bool {
        let range = self.hir.expr(expr).range();
        let written = &self.text[usize::from(range.start())..usize::from(range.end())];
        match self.hir.expr(expr) {
            ExprData::Variable { .. }
            | ExprData::Index { .. }
            | ExprData::PropertyAccess { .. }
            | ExprData::StaticPropertyAccess { .. }
            | ExprData::MethodCall { .. }
            | ExprData::StaticCall { .. }
            | ExprData::ClassConstAccess { .. }
            | ExprData::FunctionCall { .. }
            | ExprData::IndirectCall { .. }
            | ExprData::ConstantAccess { .. }
            | ExprData::Literal { .. }
            | ExprData::Instanceof { .. } => true,
            // `isset($a, $b)` is lowered to an `&&` of tests that are each the whole of it. One that
            // somebody wrote has its operands inside it.
            ExprData::Logical { right, .. } => self.hir.expr(*right).range() == range,
            // The tests the tree makes of a comparison have an operator, and `isset` and `empty`
            // do not.
            ExprData::Not { .. } | ExprData::NullTest { .. } => {
                self.operators(usize::from(range.start()), usize::from(range.end()))
                    .is_empty()
                    && ["isset", "empty"].iter().any(|construct| {
                        written
                            .get(..construct.len())
                            .is_some_and(|word| word.eq_ignore_ascii_case(construct))
                    })
            }
            _ => false,
        }
    }

    /// Whether brackets of its own are around it. The ones after an `if` are not the condition's.
    fn is_bracketed(&self, expr: ExprId, whole: bool) -> bool {
        let range = self.hir.expr(expr).range();
        let mut before = self.text[..usize::from(range.start())].trim_end();
        let mut after = self.text[usize::from(range.end())..].trim_start();
        let mut pairs = 0;
        while let (Some(outer), Some(rest)) = (before.strip_suffix('('), after.strip_prefix(')')) {
            pairs += 1;
            (before, after) = (outer.trim_end(), rest.trim_start());
        }
        pairs > usize::from(whole)
    }

    fn is_written_and(&self, expr: ExprId) -> bool {
        matches!(
            self.hir.expr(expr),
            ExprData::Logical { operator: LogicalOp::And, left, right, .. }
                if self.operator_between(*left, *right, &["&&"]).is_some()
        )
    }

    /// Where one of `operators` stands between two operands.
    fn operator_between(
        &self,
        left: ExprId,
        right: ExprId,
        operators: &[&str],
    ) -> Option<(usize, usize)> {
        let from = usize::from(self.hir.expr(left).range().end());
        let to = usize::from(self.hir.expr(right).range().start());
        self.operators(from, to)
            .into_iter()
            .find(|&(from, to)| operators.contains(&&self.text[from..to]))
    }

    /// The one comparison outside every bracket of `range`, when there is exactly one.
    fn only_operator_in(&self, range: TextRange) -> Option<(usize, usize)> {
        match self
            .operators(usize::from(range.start()), usize::from(range.end()))
            .as_slice()
        {
            [only] if !["&&", "||"].contains(&&self.text[only.0..only.1]) => Some(*only),
            _ => None,
        }
    }

    /// Every comparison and connective from `from` to `to` that stands outside brackets opened
    /// there, strings and comments aside.
    fn operators(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        // Longest first, and with what only looks like one of them.
        const TOKENS: [(&str, bool); 20] = [
            ("<<=", false),
            (">>=", false),
            ("??=", false),
            ("?->", false),
            ("<=>", false),
            ("===", true),
            ("!==", true),
            ("->", false),
            ("=>", false),
            ("<<", false),
            (">>", false),
            ("==", true),
            ("!=", true),
            ("<>", true),
            ("<=", true),
            (">=", true),
            ("&&", true),
            ("||", true),
            ("<", true),
            (">", true),
        ];
        let mut found = Vec::new();
        let mut depth = 0_i32;
        let mut at = from;
        let skipped: Vec<(usize, usize)> = self
            .hir
            .string_literals()
            .chain(self.hir.comment_ranges().iter().copied())
            .map(|range| (usize::from(range.start()), usize::from(range.end())))
            .filter(|&(start, end)| start < to && from < end)
            .collect();
        while at < to {
            if let Some(&(_, end)) = skipped
                .iter()
                .find(|&&(start, end)| start <= at && at < end)
            {
                at = end;
                continue;
            }
            let rest = &self.text.as_bytes()[at..to];
            if let Some((token, counts)) = TOKENS
                .iter()
                .find(|(token, _)| rest.starts_with(token.as_bytes()))
            {
                if *counts && depth <= 0 {
                    found.push((at, at + token.len()));
                }
                at += token.len();
                continue;
            }
            match rest[0] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        found
    }

    fn is_int(&self, expr: ExprId) -> bool {
        let at = self.hir.expr(expr).range().start();
        phrost_body::value_path_of(self.hir, expr)
            .and_then(|path| self.view.resolve_path(at, self.hir, &path, FOLLOW_LIMIT))
            .and_then(|held| self.view.scalar_named(self.hir, &held))
            .is_some_and(|builtin| builtin.unrefined() == BuiltinTy::Int)
    }
}
