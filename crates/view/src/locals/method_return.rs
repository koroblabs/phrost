//! What a method call in a path hands back, on one class the receiver has it from -- and on every
//! class of a union that has it.
//!
//! Out of `steps` because a union asks it once per class: `MethodCall|FuncCall` and `A|B` with an
//! `m()` each declare differently, and reading the first owner's alone answered `int` for an
//! `(A|B)->m()` whose `B::m()` is a `string` -- the shape a property on a union had until it was
//! joined the same way.

use phrost_body::{CallSource, ValuePath};
use phrost_hir::{FileHir, body::LiteralArgument};
use phrost_model::{Name, TextSize};
use phrost_sema::MemberKind;

use crate::{resolve::Held, view::IndexView};

/// Where in a path a method step is read, which every reader of its return needs.
#[derive(Clone, Copy)]
pub(crate) struct MethodAt<'p> {
    pub(crate) offset: TextSize,
    pub(crate) hir: &'p FileHir,
    pub(crate) path: &'p ValuePath,
    pub(crate) index: usize,
    pub(crate) budget: u8,
}

impl IndexView<'_> {
    /// What a method returns on a union whose several classes have it: each one's, joined.
    ///
    /// `None` when fewer than two operands have it, which is every receiver that is not a union,
    /// and leaves the call to the one owner `owner_of_member` names. The same reading as
    /// `property_of_each_operand`: nested unions taken apart, an intersection's part that has the
    /// method asked, each operand with its own template arguments, and an operand that has it but
    /// states no return making the whole `mixed`.
    pub(crate) fn method_of_each_operand(
        &self,
        at: MethodAt<'_>,
        held: &Held,
        name: &Name,
        arguments: &[LiteralArgument],
        call: CallSource,
        called_on: Option<&Name>,
    ) -> Option<Held> {
        let mut operands = self.union_operands(at.offset, at.hir, held)?;
        // The classes first and the returns after, so a union with one class that has the method
        // -- `Thing|MockObject` in every test with a mock -- pays a walk of its operands and not a
        // return read twice.
        let mut having = Vec::new();
        while let Some(operand) = operands.pop() {
            if let Some(inner) = self.union_operands(at.offset, at.hir, &operand.held) {
                operands.extend(inner);
                continue;
            }
            let classes = match operand.class {
                Some(class) => vec![class],
                None => self.intersection_of_held(at.offset, at.hir, &operand.held),
            };
            if let Some(class) = classes.into_iter().find(|class| {
                self.members(class.as_str())
                    .find(MemberKind::Method, name.as_str())
                    .is_some()
            }) {
                having.push((class, operand.held));
            }
        }
        if having.len() < 2 {
            return None;
        }
        let mut each = having
            .iter()
            .map(|(class, operand)| {
                self.method_return_on(
                    at,
                    class,
                    operand,
                    name,
                    arguments,
                    call,
                    called_on.cloned(),
                )
                .map(|returned| match self.kind_of_held(at.hir, &returned) {
                    Some(phrost_model::BuiltinTy::Mixed) => {
                        Held::Builtin(phrost_model::BuiltinTy::Mixed)
                    }
                    _ => returned,
                })
                .unwrap_or(Held::Builtin(phrost_model::BuiltinTy::Mixed))
            })
            .collect::<Vec<_>>();
        each.reverse();
        Some(Self::one_of(each))
    }

    /// What a method returns on one class, called on `held`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn method_return_on(
        &self,
        at: MethodAt<'_>,
        class: &Name,
        held: &Held,
        name: &Name,
        arguments: &[LiteralArgument],
        call: CallSource,
        called_on: Option<Name>,
    ) -> Option<Held> {
        let MethodAt {
            offset,
            hir,
            path,
            index,
            budget,
        } = at;
        // The same exemption the property arm makes, for the same reason: Laravel's
        // `Router::prefix()` is protected and its `__call` forwards to a registrar, so
        // reading the declaration answered `string` and reported the next call in the
        // chain as one made on it.
        if self.reaches_through_magic(offset, class.as_str(), MemberKind::Method, name.as_str()) {
            // Unless a framework says what the magic method makes of a marked one --
            // the step's value, so the chain after it goes on.
            return self.marked_method_held(class.as_str(), name.as_str());
        }
        // What the receiver itself was written with: `Collection<Item>` says what this
        // one holds, and its class's `@extends` says only what every one of them does.
        // Read once and handed to both readers -- the contract needs it for a `@return`
        // operand the class supplies, and the declaration reader for the same reason.
        let supplied = self.arguments_of_held(hir, held);
        let facts = crate::symbols::CallFacts {
            offset,
            hir,
            literals: arguments,
            call,
            budget,
            receiver: &supplied,
            // The call is an expression here, so its own arguments are read.
            written: None,
        };
        let bound = self
            .returned_from_argument(
                class.as_str(),
                name.as_str(),
                // A catalog contract is about the first argument, so a literal
                // anywhere else is not the one it means.
                arguments
                    .iter()
                    .find(|argument| argument.position == 0)
                    .map(|argument| argument.value.as_str()),
            )
            .or_else(|| self.returned_by_key(class.as_str(), name.as_str()))
            .or_else(|| self.returned_named_after(class.as_str(), name.as_str()))
            // A union the call's own shape settles, which is the one contract here that
            // needs no argument to have been written -- and cannot race the two that do,
            // because it fires only when none was.
            .or_else(|| self.returned_by_default(class.as_str(), name.as_str(), || facts.arity()))
            .or_else(|| {
                self.returned_class_named_by_argument(
                    offset,
                    class.as_str(),
                    name.as_str(),
                    arguments,
                )
            })
            // Last of the four, because a branch is allowed to say nothing: Drupal's
            // container is declared `@return ($id is class-string<T> ? T : object)`, and
            // a service id names no class -- so the honest branch is `object`, which
            // must not stand in front of the catalog that knows which class that id is.
            .or_else(|| {
                self.returned_by_method_contract(
                    class.as_str(),
                    name.as_str(),
                    called_on.clone(),
                    &facts,
                )
            });
        let reached = match bound {
            Some(bound) => bound,
            // The declaration is read once and used twice: a forwarded contract replaces
            // the class in it and keeps its shape, so both answers come from here.
            None => {
                let declared = self.member_held_on(
                    class.as_str(),
                    MemberKind::Method,
                    name.as_str(),
                    called_on,
                    &supplied,
                );
                // The lookback is asked for only when some framework contracted this
                // method name, which is a scan of a handful of short strings. Every
                // other call -- which is nearly all of them -- pays that and nothing.
                let produced_by = (!self
                    .skeleton
                    .returns()
                    .forwarded_bindings(name.as_str())
                    .is_empty()
                    || self.has_tabled_reads())
                .then(|| self.producing_call(offset, hir, path, index))
                .flatten();
                let by_key = produced_by.as_ref().map(|(m, key)| (m, key));
                self.returned_through(
                    hir,
                    class.as_str(),
                    name.as_str(),
                    by_key,
                    declared.as_ref(),
                )
                // The whole table at once: `getValue()` hands back one entry per
                // delta, each holding every property, which is a list of the shape
                // the properties describe.
                .or_else(|| self.tabled_rows(class.as_str(), name.as_str(), by_key))
                .or(declared)?
            }
        };
        // And a failure branch a literal the caller wrote out rules out, which no
        // declaration of the method can state. See `ruled_out_failures`.
        Some(self.without_a_ruled_out_failure(class.as_str(), name.as_str(), arguments, reached))
    }
}
