//! Where a type predicate can never hold, given what the value is at that point.
//!
//! PHPStan's `function.impossibleType`, and the mirror of [`impossible_instanceofs`] for the kinds
//! `is_string`, `is_int` and the rest name: every alternative the value may be is asked the
//! question the guard asks of it -- [`kind_answers`], and for `callable` and `iterable` the class
//! as well -- and the call is reported only when every one of them answers no. A `Maybe` anywhere,
//! a `mixed`, a name that resolves to no class (a template parameter) or a value nothing resolves
//! is silence.
//!
//! The always-*true* side is left out on purpose. `is_string($name)` on a parameter whose docblock
//! says `string` is defensive code over a claim PHP does not enforce, and reporting it would be
//! reporting the habit rather than a branch that cannot run.
//!
//! [`impossible_instanceofs`]: IndexView::impossible_instanceofs
//! [`kind_answers`]: IndexView::kind_answers

use phrost_hir::body::ExprData;
use phrost_model::{BuiltinTy, TextRange};

use crate::{
    resolve::{Answers, Held, UnionOperand},
    view::{FOLLOW_LIMIT, IndexView},
};

/// A type predicate that is false on every run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ImpossibleTypeCheck {
    /// The whole call.
    pub range: TextRange,
    /// The predicate as written: `is_string`.
    pub predicate: String,
    /// What the value is there, rendered.
    pub held: String,
    /// For `is_a` and `is_subclass_of`, that the call was not told to accept a class name -- so a
    /// value that can only be a string, or any other non-object, never passes.
    pub refuses_a_name: bool,
}

impl IndexView<'_> {
    /// Every type predicate in the current file that the value's type rules out.
    pub fn impossible_type_checks(&self) -> Vec<ImpossibleTypeCheck> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();

        phrost_body::visit_every_expression(hir, &mut |hir, expr| {
            let ExprData::FunctionCall {
                name, args, range, ..
            } = hir.expr(expr)
            else {
                return;
            };
            let written = hir.name_ref(*name).path.as_str();
            if let Some(call) = phrost_body::class_test_call(hir, *name, *args) {
                if let Some(found) = self.class_test_refusing(hir, call, *range, written) {
                    out.push(found);
                }
                return;
            }
            let Some(kind) = phrost_body::type_predicate(written) else {
                return;
            };
            let [only] = hir.expr_list(*args) else {
                return;
            };
            let value = match hir.expr(*only) {
                ExprData::Argument {
                    value,
                    spread: false,
                    ..
                } => *value,
                ExprData::Argument { .. } => return,
                _ => *only,
            };
            let at = hir.expr(value).range().start();
            let Some(path) = phrost_body::value_path_of(hir, value) else {
                return;
            };
            if !self.declared_where_it_is_read(at, hir, &path) {
                return;
            }
            let Some(held) = self.resolve_path(at, hir, &path, FOLLOW_LIMIT) else {
                return;
            };
            let operands = match self.union_operands(at, hir, &held) {
                Some(operands) => operands,
                None => vec![UnionOperand {
                    class: self.class_of_held(at, hir, &held),
                    kind: self.kind_of_held(hir, &held),
                    held: held.clone(),
                }],
            };
            // A nullable's null is lifted off by `union_operands`, and is an alternative too.
            if !self.proves_absent(hir, &held, BuiltinTy::Null)
                && Self::kind_answers(BuiltinTy::Null, kind) != Answers::No
            {
                return;
            }
            if operands.is_empty()
                || !operands
                    .iter()
                    .all(|operand| self.operand_answers(operand, kind) == Answers::No)
            {
                return;
            }
            let Some(rendered) = self.render_held(at, hir, &held, crate::variables::Naming::Short)
            else {
                return;
            };
            out.push(ImpossibleTypeCheck {
                range: *range,
                predicate: written.trim_start_matches('\\').to_owned(),
                held: rendered,
                refuses_a_name: false,
            });
        });

        out
    }

    /// `is_a($name, Foo::class)` on a value that cannot be an object: the call accepts a class name
    /// only when told to, so on a string -- the mistake is forgetting the `true` -- it is false on
    /// every run. PHPStan's `function.impossibleType` for the same call.
    ///
    /// Only where every alternative is a kind no object is: a `mixed`, an `object`, a class, a
    /// `callable` or an `iterable` may each be the instance the test is for.
    fn class_test_refusing(
        &self,
        hir: &phrost_hir::FileHir,
        call: phrost_body::ClassTestCall,
        range: TextRange,
        written: &str,
    ) -> Option<ImpossibleTypeCheck> {
        if call.admits_a_name {
            return None;
        }
        let at = hir.expr(call.value).range().start();
        let path = phrost_body::value_path_of(hir, call.value)?;
        if !self.declared_where_it_is_read(at, hir, &path) {
            return None;
        }
        let held = self.resolve_path(at, hir, &path, FOLLOW_LIMIT)?;
        let operands = match self.union_operands(at, hir, &held) {
            Some(operands) => operands,
            None => vec![UnionOperand {
                class: self.class_of_held(at, hir, &held),
                kind: self.kind_of_held(hir, &held),
                held: held.clone(),
            }],
        };
        let never_an_object = |kind: Option<BuiltinTy>| {
            kind.is_some_and(|kind| Self::kind_answers(kind, BuiltinTy::Object) == Answers::No)
        };
        if operands.is_empty() || !operands.iter().all(|operand| never_an_object(operand.kind)) {
            return None;
        }
        let rendered = self.render_held(at, hir, &held, crate::variables::Naming::Short)?;
        Some(ImpossibleTypeCheck {
            range,
            predicate: written.trim_start_matches('\\').to_owned(),
            held: rendered,
            refuses_a_name: true,
        })
    }

    /// Whether a property the value is read from is one its class declares.
    ///
    /// A property a framework's table types -- a Drupal field item's `$this->value`, read through
    /// `__get` -- is typed by what the schema says should be stored there, and the code testing it
    /// is usually the code that makes it so: `isset($this->value) && is_array($this->value)` in a
    /// `preSave()` that encodes the array. That is a claim about the data, not one PHP holds the
    /// value to, and "never" is not drawn from it. A `@property` tag is declared, and counts.
    fn declared_where_it_is_read(
        &self,
        at: phrost_model::TextSize,
        hir: &phrost_hir::FileHir,
        path: &phrost_body::ValuePath,
    ) -> bool {
        let Some(phrost_body::PathStep::Property(name)) = path.steps.last() else {
            return true;
        };
        let mut receiver = path.clone();
        receiver.steps.pop();
        let Some(class) = self
            .resolve_path(at, hir, &receiver, FOLLOW_LIMIT)
            .and_then(|held| self.class_of_held(at, hir, &held))
        else {
            return false;
        };
        self.members(class.as_str())
            .find(phrost_sema::MemberKind::Property, name.as_str())
            .is_some()
    }

    /// What one alternative answers to the predicate: by its kind, and by its class where the kind
    /// is an object's and the predicate is one a class can answer.
    fn operand_answers(&self, operand: &UnionOperand, kind: BuiltinTy) -> Answers {
        let Some(own) = operand.kind else {
            return Answers::Maybe;
        };
        // A name that resolves to no class -- a template parameter, a class the index does not
        // hold -- is an object only by the spelling, and "unknown" is not "never".
        if own == BuiltinTy::Object
            && !matches!(operand.held, Held::Object(_))
            && operand
                .class
                .as_ref()
                .is_none_or(|class| self.class_header(class.as_str()).is_none())
        {
            return Answers::Maybe;
        }
        let answers = Self::kind_answers(own, kind);
        match (&operand.class, kind, answers) {
            (Some(class), BuiltinTy::Callable | BuiltinTy::Iterable, Answers::Maybe) => {
                self.class_answers_kind(class.as_str(), kind)
            }
            _ => answers,
        }
    }
}
