//! One call, as a place for the code of what it calls.

use phrost_body::{ArgumentEffect, ArgumentSite, CallSite, ValueTaken};
use phrost_hir::{
    ExprId,
    body::{ClassTarget, ExprData},
};
use phrost_model::{Name, RelativeTy, TextRange, TextSize};

use super::slot::{Shape, Slot};
use crate::{detached_code::Code, view::IndexView};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CallPlace {
    /// The whole call, its receiver included.
    pub range: TextRange,
    pub slot: Slot,
    pub on: CalledOn,
    pub arguments: Vec<PassedArgument>,
    /// The statement it is the whole of.
    pub statement: Option<CallStatement>,
    /// The class it is written in.
    pub class: Option<Name>,
    /// Every variable of the declaration it is written in.
    pub names: Vec<Name>,
    /// Whether something may write through what the call gives back.
    pub is_borrowed: bool,
}

/// What the call is on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CalledOn {
    /// A function, or a static method by its class's name.
    Nobody,
    /// `self::`, `static::`, `parent::`.
    Relative(RelativeTy),
    Object {
        value: PassedValue,
        nullsafe: bool,
        /// The line break written before the `->`, with the indentation after it.
        breaks: Option<String>,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PassedArgument {
    pub label: Option<Name>,
    pub spread: bool,
    pub value: PassedValue,
}

/// An expression the call evaluates before the code it runs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PassedValue {
    pub range: TextRange,
    pub shape: Shape,
    pub effect: ArgumentEffect,
    /// Every variable in it.
    pub names: Vec<Name>,
    /// Whether it is the same whenever it is read, for as long as nobody writes those.
    pub is_settled: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CallStatement {
    pub range: TextRange,
    pub takes: Taken,
    /// Whether a `try` around it could show how far the call got.
    pub is_tried: bool,
    /// Whether several statements can stand where this one does: a list of them, and a line of its
    /// own.
    pub makes_room: bool,
    pub indent: String,
}

/// What the statement does with the value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Taken {
    Dropped,
    Returned,
    Assigned {
        target: TextRange,
        /// The variable, where the target is just one.
        variable: Option<Name>,
        /// Whether finding the target does anything of its own.
        is_plain: bool,
    },
}

impl IndexView<'_> {
    /// Whether the file calls a method by a name it works out as it runs.
    pub fn calls_a_computed_name(&self) -> bool {
        self.current()
            .is_some_and(|open| phrost_body::calls_a_computed_name(open.hir()))
    }

    /// The call whose callee is named at `callee`, as a place for other code.
    pub fn call_place(&self, callee: TextRange) -> Option<CallPlace> {
        let open = self.current()?;
        let code = Code {
            hir: open.hir(),
            text: open.text(),
        };
        let hir = code.hir;
        let id = phrost_body::call_named_at(hir, callee)?;
        let range = hir.expr(id).range();
        let calls = self.file_calls();
        let call = calls.iter().find(|call| call.callee_range == callee)?;

        let on = match hir.expr(id) {
            ExprData::MethodCall {
                receiver, nullsafe, ..
            } => CalledOn::Object {
                value: code.passed(*receiver),
                nullsafe: *nullsafe,
                breaks: code.break_after(hir.expr(*receiver).range()),
            },
            ExprData::StaticCall { class, .. } => match class {
                ClassTarget::Relative { relative, .. } => CalledOn::Relative(*relative),
                ClassTarget::Named { .. } => CalledOn::Nobody,
                // `$order::make()`, whose class is the value's to say.
                ClassTarget::Expr { .. } => return None,
            },
            _ => CalledOn::Nobody,
        };
        let around = self
            .enclosing_declaration(range.start())
            .map(|declared| declared.full_range)
            .unwrap_or_else(|| TextRange::new(TextSize::from(0), TextSize::of(code.text)));
        let mut names: Vec<Name> = phrost_body::variables_written_in(hir, around)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        names.dedup();

        Some(CallPlace {
            range,
            slot: code.slot_around(range),
            on,
            arguments: call
                .arguments
                .iter()
                .map(|argument: &ArgumentSite| PassedArgument {
                    label: argument.name.clone(),
                    spread: argument.spread,
                    value: code.passed(argument.value),
                })
                .collect(),
            statement: self.statement_around(&code, range),
            class: self.enclosing_class(range.start()),
            names,
            is_borrowed: self.may_be_written_through(&code, &calls, id),
        })
    }

    fn statement_around(&self, code: &Code<'_>, call: TextRange) -> Option<CallStatement> {
        let hir = code.hir;
        let found = phrost_body::statement_of_call(hir, call)?;
        let before = &code.text[..code.before_blank(usize::from(found.range.start()))];
        // A `:` is a `case`'s or an `if:`'s, never a ternary's: that is no place for a statement.
        let in_a_list = before.ends_with(['{', '}', ';', ':']) || before.ends_with("<?php");
        Some(CallStatement {
            range: found.range,
            takes: match found.takes {
                ValueTaken::Dropped => Taken::Dropped,
                ValueTaken::Returned => Taken::Returned,
                ValueTaken::Assigned(target) => Taken::Assigned {
                    target: hir.expr(target).range(),
                    variable: match hir.expr(target) {
                        ExprData::Variable { name, .. } => Some(name.clone()),
                        _ => None,
                    },
                    is_plain: phrost_body::argument_effect(hir, target) == ArgumentEffect::Nothing,
                },
            },
            is_tried: found.is_tried,
            makes_room: in_a_list && code.whole_lines(found.range).is_some(),
            indent: self.indentation_at(found.range.start()),
        })
    }

    /// `foreach (f() as &$one)`, and an argument taken by reference.
    fn may_be_written_through(&self, code: &Code<'_>, calls: &[CallSite], id: ExprId) -> bool {
        let range = code.hir.expr(id).range();
        phrost_body::is_walked_by_reference(code.hir, range)
            || calls.iter().any(|call| {
                call.arguments.iter().any(|argument| argument.value == id)
                    && self.passed_by_reference(code.hir, call, id) == Some(true)
            })
    }
}

impl Code<'_> {
    fn break_after(&self, range: TextRange) -> Option<String> {
        let rest = &self.text[usize::from(range.end())..];
        let blank = &rest[..rest.len() - rest.trim_start().len()];
        blank.contains('\n').then(|| blank.to_owned())
    }

    fn passed(&self, expr: ExprId) -> PassedValue {
        let range = self.hir.expr(expr).range();
        let mut names: Vec<Name> = phrost_body::variables_written_in(self.hir, range)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        names.dedup();
        PassedValue {
            range,
            shape: self.shape_of(expr),
            effect: phrost_body::argument_effect(self.hir, expr),
            names,
            is_settled: phrost_body::reads_only_locals(self.hir, expr),
        }
    }
}
