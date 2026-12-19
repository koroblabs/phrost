//! Calls, PHP 8.1 partial application / first-class callables, and the argument lists both write.

use lspkit_arena::IdSlice;
use mago_span::HasSpan as _;
use mago_syntax::cst::{
    Argument, ArgumentList, Expression, NamedArgument, PartialArgument, PartialArgumentList,
    PositionalArgument,
};
use phrost_hir::{
    ExprId, ImportKind,
    body::{CallableReceiver, ExprData, Partial, PartialSlot},
};
use phrost_model::TextRange;
use phrost_syntax::identifier_text;

use crate::lowerer::Lowerer;

impl<'p> Lowerer<'_, 'p> {
    /// That `preg_match($pattern, $subject, $matches)` fills `$matches`, and with what when the
    /// call says -- see `ExprData::FunctionCall::written_back`.
    ///
    /// By name, as PHP resolves an unqualified call it has no namespaced function for; a project
    /// declaring its own `preg_match` in a namespace is not a thing anybody writes. Positional
    /// arguments only, since a named or spread one moves the out-parameter somewhere this would
    /// have to look the signature up to find.
    fn matches_written_back(
        &mut self,
        identifier: &mago_syntax::cst::Identifier<'_>,
        list: &ArgumentList<'p>,
        literals: &[phrost_hir::body::LiteralArgument],
    ) -> Option<(u16, Option<phrost_hir::TypeRefId>)> {
        let written = identifier_text(identifier.value());
        if !written
            .strip_prefix('\\')
            .unwrap_or(&written)
            .eq_ignore_ascii_case("preg_match")
        {
            return None;
        }
        let positional = list
            .arguments
            .iter()
            .all(|argument| matches!(argument, Argument::Positional(written) if written.ellipsis.is_none()));
        if !positional || !(3..=5).contains(&list.arguments.len()) {
            return None;
        }
        Some((2, self.matches_shape(list, literals)))
    }

    /// What a written pattern leaves in `$matches`: `array{}` when nothing matched, and otherwise
    /// `[0]` and a key per group, those after the last group every match fills being optional. See
    /// [`super::regex::capture_groups`].
    ///
    /// Only with the default flags -- none written, or a literal `0` -- since each flag changes
    /// what every element is, and those are the declaration's to say. `None` wherever the
    /// declaration is the better answer.
    fn matches_shape(
        &mut self,
        list: &ArgumentList<'p>,
        literals: &[phrost_hir::body::LiteralArgument],
    ) -> Option<phrost_hir::TypeRefId> {
        use phrost_hir::TypeRefData;
        use phrost_model::BuiltinTy;

        let pattern = literals.iter().find(|literal| literal.position == 0)?;
        if pattern.kind != phrost_hir::body::ArgumentLiteral::Text {
            return None;
        }
        if list.arguments.len() > 3
            && !literals.iter().any(|literal| {
                literal.position == 3
                    && literal.kind == phrost_hir::body::ArgumentLiteral::Number
                    && literal.value.as_str() == "0"
            })
        {
            return None;
        }
        let groups = super::regex::capture_groups(pattern.value.as_str())?;
        // A key is there when some group from it onwards took part, and certainly there when one
        // that every match fills does.
        let last_certain = groups
            .iter()
            .rposition(|group| group.certain)
            .map_or(0, |index| index + 1);
        let string = self
            .builder
            .add_type_ref(TypeRefData::Builtin(BuiltinTy::String));
        let mut fields = Vec::with_capacity(groups.len() * 2 + 1);
        let mut field = |lowerer: &mut Self, key: &str, optional: bool| {
            let key = lowerer.interner.name(key);
            fields.push(lowerer.builder.add_type_ref(TypeRefData::ShapeField {
                key,
                optional,
                ty: string,
            }));
        };
        field(self, "0", false);
        for (index, group) in groups.iter().enumerate() {
            let number = index + 1;
            let optional = number > last_certain;
            if let Some(name) = &group.name {
                field(self, name, optional);
            }
            field(self, &number.to_string(), optional);
        }
        let fields = self.builder.alloc_type_ref_list(&fields);
        let matched = self.builder.add_type_ref(TypeRefData::Shape {
            fields,
            open: false,
            list: false,
        });
        let none = self.builder.alloc_type_ref_list(&[]);
        let unmatched = self.builder.add_type_ref(TypeRefData::Shape {
            fields: none,
            open: false,
            list: false,
        });
        let operands = self.builder.alloc_type_ref_list(&[unmatched, matched]);
        Some(self.builder.add_type_ref(TypeRefData::Union(operands)))
    }

    pub(crate) fn call(&mut self, call: &mago_syntax::cst::Call<'p>, range: TextRange) -> ExprData {
        use mago_syntax::cst::Call;

        match call {
            Call::Function(call) => {
                let args = self.arguments(Some(&call.argument_list));
                let literal_arguments = self.literal_arguments(&call.argument_list);
                // A written callee is a name to resolve; anything else is a value to type.
                match call.function {
                    Expression::Identifier(identifier) => ExprData::FunctionCall {
                        name: self.name_ref_of(identifier, ImportKind::Function),
                        written_back: self.matches_written_back(
                            identifier,
                            &call.argument_list,
                            &literal_arguments,
                        ),
                        args,
                        literal_arguments,
                        range,
                    },
                    callee => ExprData::IndirectCall {
                        callee: self.expression(callee),
                        args,
                        range,
                    },
                }
            }
            Call::Method(call) => {
                let receiver = self.expression(call.object);
                let (name, selector) = self.member_selector(&call.method);
                ExprData::MethodCall {
                    receiver,
                    name,
                    selector,
                    name_range: self.within_the_text(call.method.span()),
                    literal_arguments: self.literal_arguments(&call.argument_list),
                    args: self.arguments(Some(&call.argument_list)),
                    nullsafe: false,
                    range,
                }
            }
            Call::NullSafeMethod(call) => {
                let receiver = self.expression(call.object);
                let (name, selector) = self.member_selector(&call.method);
                ExprData::MethodCall {
                    receiver,
                    name,
                    selector,
                    name_range: self.within_the_text(call.method.span()),
                    literal_arguments: self.literal_arguments(&call.argument_list),
                    args: self.arguments(Some(&call.argument_list)),
                    nullsafe: true,
                    range,
                }
            }
            Call::StaticMethod(call) => {
                let class = self.class_target(call.class);
                let (name, selector) = self.member_selector(&call.method);
                ExprData::StaticCall {
                    class,
                    name,
                    selector,
                    name_range: self.within_the_text(call.method.span()),
                    literal_arguments: self.literal_arguments(&call.argument_list),
                    args: self.arguments(Some(&call.argument_list)),
                    range,
                }
            }
        }
    }

    /// `strlen(...)`, `$repo->find(...)`, `Repo::find(...)` -- PHP 8.1's first-class callables.
    ///
    /// Not lowered as a call, because it is not one: it *builds* a `Closure` and the callee is never
    /// entered. Lowering it as a call would give `$fn = Repo::find(...)` the return type of `find`,
    /// which is a confidently wrong type where there had been none -- and would make every
    /// argument-count and argument-type check fire on a call with no arguments.
    ///
    /// What it must do is put the names in the right symbol tables. Before this, the whole shape
    /// fell through to the generic walk, which found a bare identifier and recorded `Repo` as a
    /// *constant* -- so goto, hover, find-references and rename all searched the wrong table, and
    /// an import used only from `Repo::find(...)` read as unused. PHP 8.1 is not a corner.
    ///
    /// The two member forms get [`ExprData::CallableMember`], which carries the method name, so
    /// `member_site_at` finds it and hover, goto, find-references and rename answer on `find` the
    /// way they do everywhere else. It is deliberately reachable from the member-site walk and not
    /// from the call-site one. The function form gets [`ExprData::CallableFunction`], which carries
    /// only the name reference, because a function has no receiver and so no member site.
    ///
    /// Either way the node *is* the value: the closure it builds hands back whatever the callee
    /// returns, and that is read off the node by the layer with a catalog. Everything downstream of
    /// a first-class callable was dead while this shape had no node at all -- `$fn = $this->find(...)`
    /// then `$fn(1)->title()` reaches the title.
    pub(crate) fn partial_application(
        &mut self,
        partial_application: &mago_syntax::cst::PartialApplication<'p>,
        range: TextRange,
    ) -> ExprData {
        use mago_syntax::cst::PartialApplication;

        // `(...)` is PHP 8.1's first-class callable; anything else between the parentheses is
        // PHP 8.6's partial application -- `formatPair('id:', ?)` -- which is the same value with
        // some parameters bound. Both are one node with the slots on it, because both are a
        // `Closure` handing back what the callee returns and differ only in which parameters it
        // still takes.
        let list = partial_application.get_argument_list();

        match partial_application {
            PartialApplication::Function(application) => match application.function {
                // A written callee is a name in the function table, exactly as it is for a call. No
                // member site: a function has no receiver, and the name reference already puts it
                // where goto and find-references look.
                Expression::Identifier(identifier) => {
                    let name = self.name_ref_of(identifier, ImportKind::Function);
                    ExprData::CallableFunction {
                        name,
                        range,
                        partial: self.partial(list),
                    }
                }
                // `$f(1, ?)`: a callable value partially applied names no declaration to read, so
                // it stays unmodelled with everything it wrote lowered.
                callee => {
                    let mut inner = vec![self.expression(callee)];
                    inner.extend(self.partial_argument_values(list));
                    ExprData::Unmodelled {
                        inner: self.builder.alloc_expr_list(&inner),
                        range,
                    }
                }
            },
            PartialApplication::Method(application) => {
                let receiver = self.expression(application.object);
                // A computed selector -- `$obj->$name(...)` -- is a value, and is kept either way:
                // it holds a variable, and one nothing can reach is one a rename would not change.
                let (name, selector) = self.member_selector(&application.method);
                let partial = self.partial(list);
                ExprData::CallableMember {
                    receiver: CallableReceiver::Value(receiver),
                    name,
                    selector,
                    name_range: self.within_the_text(application.method.span()),
                    range,
                    partial,
                    // `(...)` says outright that a method is named and not called.
                    presumed: false,
                }
            }
            PartialApplication::StaticMethod(application) => {
                // The class is recorded class-like whichever form this is, which is the table an
                // import is bound in and the one goto has to search.
                let class = self.class_target(application.class);
                let (name, selector) = self.member_selector(&application.method);
                let partial = self.partial(list);
                ExprData::CallableMember {
                    receiver: CallableReceiver::Class(class),
                    name,
                    selector,
                    name_range: self.within_the_text(application.method.span()),
                    range,
                    partial,
                    // `(...)` says outright that a method is named and not called.
                    presumed: false,
                }
            }
        }
    }

    /// The slots of a callable's parentheses, and the values its bound ones were given.
    ///
    /// `None` for `(...)`, which binds nothing; see [`Partial`].
    fn partial(&mut self, list: &PartialArgumentList<'p>) -> Option<Box<Partial>> {
        if list.is_first_class_callable() {
            return None;
        }
        let mut slots = Vec::with_capacity(list.arguments.len());
        let mut args = Vec::new();
        for argument in list.arguments.iter() {
            match argument {
                PartialArgument::Positional(positional) => {
                    slots.push(PartialSlot::Bound);
                    args.push(self.positional_argument(positional));
                }
                PartialArgument::Named(named) => {
                    let name = self.interner.name(&identifier_text(named.name.value));
                    slots.push(PartialSlot::NamedBound(name));
                    args.push(self.named_argument(named));
                }
                PartialArgument::NamedPlaceholder(placeholder) => {
                    let name = self.interner.name(&identifier_text(placeholder.name.value));
                    slots.push(PartialSlot::NamedHole(name));
                }
                PartialArgument::Placeholder(_) => slots.push(PartialSlot::Hole),
                PartialArgument::VariadicPlaceholder(_) => slots.push(PartialSlot::Rest),
            }
        }
        Some(Box::new(Partial {
            slots: slots.into_boxed_slice(),
            args: self.builder.alloc_expr_list(&args),
        }))
    }

    /// `$x |> f(...)`: PHP 8.5's pipe, lowered as the call it makes.
    ///
    /// The operator passes its left operand as the sole argument of the callable on its right and
    /// hands back what that returns, so `$title |> trim(...) |> createDate(...)` *is*
    /// `createDate(trim($title))`. A node of its own would need every reader of a call -- hover,
    /// goto, the argument checks, the chain resolver -- taught a second spelling of one, where the
    /// call node already says everything the pipe does. A first-class callable names its callee and
    /// becomes that call with one argument; anything else on the right is a value being called,
    /// which is [`ExprData::IndirectCall`]'s shape already.
    ///
    /// The input is lowered first, because PHP evaluates it first.
    pub(crate) fn pipe(&mut self, pipe: &mago_syntax::cst::Pipe<'p>, range: TextRange) -> ExprData {
        use mago_syntax::cst::PartialApplication;

        let input = self.expression(pipe.input);
        // Nothing here decides a type off a literal: what is piped is a value, and `'x' |> f(...)`
        // is not a thing anybody writes.
        let literal_arguments = Box::default();

        // `f(...)` takes the piped value as its only argument, and PHP 8.6's `f($a, ?)` takes it in
        // the one hole -- `$users |> array_map(fn ($u) => $u->name(), ?)` *is*
        // `array_map(fn ($u) => $u->name(), $users)`, and lowered as the closure called with the
        // value, a callback written inside it read the whole piped list as its parameter. Any
        // other partial -- a named hole, a `...`, two holes -- stays the closure it builds.
        if let Expression::PartialApplication(partial) = pipe.callable
            && let Some(ids) = self.piped_arguments(partial.get_argument_list(), input)
        {
            let args = self.builder.alloc_expr_list(&ids);
            match partial {
                PartialApplication::Function(application) => match application.function {
                    Expression::Identifier(identifier) => {
                        return ExprData::FunctionCall {
                            name: self.name_ref_of(identifier, ImportKind::Function),
                            args,
                            literal_arguments,
                            written_back: None,
                            range,
                        };
                    }
                    callee => {
                        return ExprData::IndirectCall {
                            callee: self.expression(callee),
                            args,
                            range,
                        };
                    }
                },
                PartialApplication::Method(application) => {
                    let receiver = self.expression(application.object);
                    let (name, selector) = self.member_selector(&application.method);
                    return ExprData::MethodCall {
                        receiver,
                        name,
                        selector,
                        name_range: self.within_the_text(application.method.span()),
                        literal_arguments,
                        args,
                        nullsafe: false,
                        range,
                    };
                }
                PartialApplication::StaticMethod(application) => {
                    let class = self.class_target(application.class);
                    let (name, selector) = self.member_selector(&application.method);
                    return ExprData::StaticCall {
                        class,
                        name,
                        selector,
                        name_range: self.within_the_text(application.method.span()),
                        literal_arguments,
                        args,
                        range,
                    };
                }
            }
        }

        ExprData::IndirectCall {
            callee: self.expression(pipe.callable),
            args: self.builder.alloc_expr_list(&[input]),
            range,
        }
    }

    /// The arguments a pipe's callable is called with, when its parentheses leave exactly one place
    /// for the piped value: `(...)`, or positional values around one `?`.
    ///
    /// The shape is checked before anything is lowered, so a list that does not qualify is lowered
    /// once, by the closure it builds, and never twice.
    fn piped_arguments(
        &mut self,
        list: &PartialArgumentList<'p>,
        input: ExprId,
    ) -> Option<Vec<ExprId>> {
        if list.is_first_class_callable() {
            return Some(vec![input]);
        }
        let positional = list.arguments.iter().all(|argument| {
            matches!(
                argument,
                PartialArgument::Positional(_) | PartialArgument::Placeholder(_)
            )
        });
        let holes = list
            .arguments
            .iter()
            .filter(|argument| matches!(argument, PartialArgument::Placeholder(_)))
            .count();
        if !positional || holes != 1 {
            return None;
        }
        Some(
            list.arguments
                .iter()
                .map(|argument| match argument {
                    PartialArgument::Positional(positional) => self.positional_argument(positional),
                    _ => input,
                })
                .collect(),
        )
    }

    pub(crate) fn arguments(&mut self, list: Option<&ArgumentList<'p>>) -> IdSlice<ExprId> {
        let Some(list) = list else {
            return IdSlice::EMPTY;
        };

        // Arguments keep their written order. Matching a name to a parameter needs the callee's
        // signature, which is a question for a layer with a catalog and not for lowering.
        let ids = list
            .arguments
            .iter()
            .map(|argument| self.argument(argument))
            .collect::<Vec<_>>();
        self.builder.alloc_expr_list(&ids)
    }

    /// Lowers one argument, wrapping it only when it says more than its expression does.
    fn argument(&mut self, argument: &Argument<'p>) -> ExprId {
        match argument {
            Argument::Positional(positional) => self.positional_argument(positional),
            Argument::Named(named) => self.named_argument(named),
        }
    }

    /// `$foo`, or `...$rest`.
    fn positional_argument(&mut self, positional: &PositionalArgument<'p>) -> ExprId {
        // A plain positional argument is its expression; there is nothing else to record.
        if positional.ellipsis.is_none() {
            return self.expression(positional.value);
        }
        let range = self.within_the_text(positional.span());
        let value = self.expression(positional.value);
        self.builder.add_expr(ExprData::Argument {
            name: None,
            spread: true,
            value,
            range,
        })
    }

    /// `name: $foo`.
    ///
    /// A name is enough on its own: everything that reads this wants to know whether the argument
    /// was written by name, and a named spread -- legal, and about as common as it sounds -- is
    /// already covered by that.
    fn named_argument(&mut self, named: &NamedArgument<'p>) -> ExprId {
        let range = self.within_the_text(named.span());
        let name = self.interner.name(&identifier_text(named.name.value));
        let value = self.expression(named.value);
        self.builder.add_expr(ExprData::Argument {
            name: Some(name),
            spread: false,
            value,
            range,
        })
    }

    /// The arguments of an attribute.
    ///
    /// Separate from [`Self::arguments`] because mago parses an attribute's list as the partial form
    /// that first-class callable syntax also uses. A placeholder cannot be written in an attribute,
    /// so the two forms that can are lowered and the rest are left out rather than invented.
    pub(crate) fn partial_arguments(
        &mut self,
        list: Option<&PartialArgumentList<'p>>,
    ) -> IdSlice<ExprId> {
        let Some(list) = list else {
            return IdSlice::EMPTY;
        };
        let ids = self.partial_argument_values(list);
        self.builder.alloc_expr_list(&ids)
    }

    /// The expressions a partial argument list wrote, in written order.
    ///
    /// Three of the five shapes are placeholders -- `?`, `...`, `name: ?` -- and write no expression
    /// at all, so a first-class callable's list is empty and there is nothing for its node to carry.
    fn partial_argument_values(&mut self, list: &PartialArgumentList<'p>) -> Vec<ExprId> {
        list.arguments
            .iter()
            .filter_map(|argument| match argument {
                PartialArgument::Positional(positional) => {
                    Some(self.positional_argument(positional))
                }
                PartialArgument::Named(named) => Some(self.named_argument(named)),
                _ => None,
            })
            .collect()
    }
}
