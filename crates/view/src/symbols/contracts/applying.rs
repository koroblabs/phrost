//! Applying a method's or a function's written contract to a call, and the checks that say whether
//! the answer it gives may stand beside what the declaration itself returns.

use super::*;

impl IndexView<'_> {
    /// The factory's answer beside what the declaration itself returns, where the two are unrelated.
    ///
    /// `createMock(string $type): MockObject` with `@return MockObject&T` is the shape, and both
    /// halves are true at once: PHP enforces the hint, so the value *is* a `MockObject`, and the tag
    /// says it is also whatever the call named. A test then calls the mocked class's methods through
    /// it and PHPUnit's own on the same value -- 521 `undefined-method` on one framework's tests for
    /// reading only one of them.
    ///
    /// Only where neither class is the other's: a hint that is a supertype of what the call named
    /// says nothing the named class does not, and a hint that is a *subtype* is the better answer
    /// the reader already has. Unrelated is the case an intersection was written for.
    pub(crate) fn beside_the_declared_return(
        &self,
        entry: &phrost_sema::ResolvedMember,
        beside: bool,
        named: Held,
    ) -> Held {
        // Only where the tag wrote an intersection. Asked of every factory it is two hierarchy walks
        // per call for an answer almost no declaration wants -- 15 ms of a 180 ms sweep -- and it
        // would compose a hint the author never wrote beside the template.
        if !beside {
            return named;
        }
        let Held::Class(found) = &named else {
            return named;
        };
        let Some(declared) = entry
            .row
            .ty
            .and_then(|ty| self.class_of_stored(ty, None))
            .filter(|declared| {
                !declared.as_str().eq_ignore_ascii_case(found.as_str())
                    && !self.descends_from(found.as_str(), declared.as_str(), HIERARCHY_DEPTH)
                    && !self.descends_from(declared.as_str(), found.as_str(), HIERARCHY_DEPTH)
            })
        else {
            return named;
        };
        Self::all_of(vec![Held::Class(declared), named])
    }

    /// Whether a method's declared return type is the bare `object` builtin.
    ///
    /// What stands in for [`Self::declares_return_operand`] where there is nothing to select from.
    /// A contract that picks a branch is safe because the branch is one the declaration wrote; a
    /// contract that says which *class* an `object` is cannot be safe that way, because `object`
    /// writes no branches and every class satisfies it. So the check runs the other direction: the
    /// declaration has to be saying nothing at all. Anything narrower -- a class, a union, a
    /// nullable -- is a declaration with an opinion, and a contributed rule does not get to
    /// contradict one.
    ///
    /// That makes the narrowing sound rather than merely useful: it happens strictly inside the
    /// declared type, so it can never disagree with what the runtime enforces. And it disarms the
    /// contract by itself if the framework ever types the method, silently and in the direction that
    /// says nothing.
    ///
    /// Climbing when the found row declares nothing, because that is what reading the declaration
    /// means here: `ClassResolver::getInstanceFromDefinition` is `{@inheritdoc}` over the
    /// interface's `@return object`, and the interface is where the type is written.
    pub(crate) fn declares_only_an_object(
        &self,
        class_fqn: &str,
        method: &str,
        entry: &phrost_sema::ResolvedMember,
    ) -> bool {
        let Some(declared) = self.declared_ty(&entry.row).or_else(|| {
            self.inherited_ty(class_fqn, MemberKind::Method, method, INHERIT_DEPTH)
                .map(|(ty, _)| ty)
        }) else {
            return false;
        };
        // `?object` too, which is the same statement with a null on it -- and a contributed rule
        // answers without that null on purpose. Symfony's container declares
        // `get(string $id, int $invalidBehavior = self::EXCEPTION_ON_INVALID_REFERENCE): ?object`,
        // so the null is what the *second* argument opts into and 295 of the 296 `get(X::class)`
        // calls on one real checkout do not write it. Keeping it would put a
        // `possibly-null-receiver` on all 295 to be right about the one -- which is the trade the
        // other way round from the one §5 protects, since the noise is on calls that cannot be
        // null rather than a null being hidden.
        matches!(
            self.skeleton.types().get(declared),
            phrost_ty::TypeRef::Builtin(phrost_model::BuiltinTy::Object)
        ) || matches!(
            self.skeleton.types().get(declared),
            phrost_ty::TypeRef::Nullable(inner)
                if matches!(
                    self.skeleton.types().get(*inner),
                    phrost_ty::TypeRef::Builtin(phrost_model::BuiltinTy::Object)
                )
        )
    }

    /// What a method's contract gives back for this call.
    ///
    /// Two shapes from one lookup, because a member carries one contract and flattening its class
    /// twice would be paid by every method call on every path this walks. A conditional return is a
    /// branch the call settles; a `@return Bar<T>` is a class the declaration wrote out with
    /// arguments only the call can fill.
    ///
    /// `$mapper->map(Foo::class)`: the declaration says the result is a `T` when the argument names a
    /// class and `mixed` when it does not, and only the call says which. The scope travels with the
    /// branch for the reason every other stored type carries one -- a branch may be written `static`.
    pub(crate) fn returned_by_method_contract(
        &self,
        class_fqn: &str,
        method: &str,
        called_on: Option<Name>,
        at: &CallFacts<'_>,
    ) -> Option<Held> {
        let table = self.members(class_fqn);
        let entry = table.find(MemberKind::Method, method)?;

        // Forwarded to another class's instance, whose templates the call's receiver is then what
        // binds -- see `member_held_on`, which does the same for a declared return.
        if entry.forwarded
            && let Some((mixin, arguments)) =
                self.implied_forward(class_fqn, called_on.as_ref(), MemberKind::Method, method)
        {
            let at = CallFacts {
                receiver: &arguments,
                ..*at
            };
            return self.returned_by_method_contract(mixin.as_str(), method, None, &at);
        }

        // `Closure::fromCallable($f)` is `$f` made into a `Closure`, so invoking it does what
        // invoking `$f` does -- a pair, a first-class callable, a name of a runtime function. PHP's
        // own, and no docblock can say it: the stub's `@return Closure` names the class and not the
        // call it wraps.
        if class_fqn
            .trim_start_matches('\\')
            .eq_ignore_ascii_case("Closure")
            && method.eq_ignore_ascii_case("fromCallable")
        {
            let wrapped = at.written_argument(&entry.row.params, 0)?;
            let returns = self.callback_held(at, wrapped)?;
            return Some(Held::Callable(Box::new(crate::resolve::Callable {
                returns,
                literal: None,
            })));
        }

        let contract = entry.row.contract.as_deref()?;

        // Who wrote the declaration decides what `self` means, exactly as it does for a declared
        // return type.
        let declaring = match &entry.provenance {
            MemberProvenance::Own | MemberProvenance::Trait(_) => None,
            MemberProvenance::Inherited(fqn) | MemberProvenance::Interface(fqn) => {
                Some(fqn.clone())
            }
        };
        // The class the table belongs to rather than the one the call was made on, for the reason
        // `member_held_on` gives.
        let found_on = self.members_owner(class_fqn)?;
        let called = called_on.unwrap_or_else(|| found_on.clone());
        let scope = RelativeScope {
            declaring: declaring.unwrap_or(found_on),
            called,
        };

        // A class with arguments is not a branch: nothing is being chosen between, and the arguments
        // come from the call -- or from the receiver, for a slot naming one of the class's own
        // templates. Under the call's scope, because the class may be the receiver's own:
        // `Collection::map()` is `static<TKey, TMapValue>`, where `static` is whatever collection
        // it was called on and `TKey` what that one was written with. Read without one, `static`
        // named nothing and every `->map(...)` ended the chain it was in.
        if let phrost_sema::Contract::ReturnsApplied {
            class,
            arguments,
            many,
            alternatives,
        } = contract
        {
            let filled = arguments
                .iter()
                .map(|branch| {
                    let held = self.held_of_branch(
                        at,
                        branch.clone(),
                        &entry.row.params,
                        Some(scope.clone()),
                    )?;
                    Some(self.as_a_class_argument(at, branch, &entry.row.params, held))
                })
                .collect();
            return self
                .applied_either(at, *class, alternatives, filled, Some(&scope))
                .map(|held| Shape::of(None, *many).around(held));
        }

        // The entry of a constant's table at the key the call passed -- `self::TABLE[T]` means the
        // declaring class's table, as `self` on any return does.
        if let phrost_sema::Contract::ConstantEntry { table, parameter } = contract {
            return self.constant_entry_held(
                at,
                &entry.row.params,
                table,
                *parameter,
                Some(&scope),
            );
        }

        // A union whose operands are bound by different things: one by an argument's type and one by
        // what the receiver was written with. Every operand has to answer -- a union with an
        // unresolved operand dropped is narrower than the truth, and a type narrower than the truth
        // reports correct code.
        if let phrost_sema::Contract::ReturnsOneOf(operands) = contract {
            let mut held = Vec::with_capacity(operands.len());
            for operand in operands.iter().cloned() {
                held.push(self.held_of_branch(
                    at,
                    operand,
                    &entry.row.params,
                    Some(scope.clone()),
                )?);
            }
            return Some(Self::one_of(held));
        }

        // A method is never the runtime's replace family; see `settled_branch`.
        let branch = self.settled_branch(at, contract, &entry.row.params, false)?;
        self.held_of_settled(at, branch, &entry.row.params, Some(scope))
    }

    /// The same, for a free function: `response(null)` against
    /// `@return ($content is null ? ResponseFactory : HttpResponse)`, or `array_pop($items)` against
    /// `@return ($array is non-empty-array ? V : V|null)`.
    pub(crate) fn returned_by_function_contract(
        &self,
        fqn: &str,
        at: &CallFacts<'_>,
    ) -> Option<Held> {
        let contract = self.function_contract(fqn)?;
        // The signature, and only once the contract says there is something to read: matching a name
        // to a parameter needs the list, and reading it for every call would be a clone per call for
        // the nearly-every function that promises nothing.
        let params = self.function_params(fqn)?;

        // Every kind of contract, which this used to be half of: only a *conditional* was read, so a
        // free function's `@template T` + `@param class-string<T>` + `@return T` -- the factory shape
        // -- answered whatever the hint said. That matters more than it sounds for a framework whose
        // `.module`, `.inc` and `.install` files are free functions by definition.
        match contract {
            // A class with arguments is not a branch: nothing is being chosen between, and the
            // arguments come from the call.
            phrost_sema::Contract::ReturnsApplied {
                class,
                arguments,
                many,
                alternatives,
            } => {
                let filled = arguments
                    .iter()
                    .map(|branch| {
                        let held = self.held_of_branch(at, branch.clone(), &params, None)?;
                        Some(self.as_a_class_argument(at, branch, &params, held))
                    })
                    .collect();
                self.applied_either(at, *class, alternatives, filled, None)
                    .map(|held| Shape::of(None, *many).around(held))
            }
            // The null the tag wrote goes back on: `class-string<T>` says which class and nothing
            // about whether one was found, so `@return ?T` is that class with the declaration's own
            // null over it.
            phrost_sema::Contract::ReturnsArgumentClass {
                parameter,
                absent,
                many,
                // A free function has no member row to read a hint off, and an intersection on one
                // is not a shape anybody writes.
                beside: _,
            } => self
                .class_named_at(at, &params, *parameter)
                .map(Held::Class)
                .map(|held| Shape::of(*absent, *many).around(held)),
            // The entry of a constant's table at the key the call passed.
            phrost_sema::Contract::ConstantEntry { table, parameter } => {
                self.constant_entry_held(at, &params, table, *parameter, None)
            }
            _ => {
                let internal = self.function_location(fqn).is_some_and(|declared| {
                    self.skeleton
                        .file(declared.file)
                        .is_some_and(|file| file.origin() == phrost_model::SourceOrigin::Stub)
                });
                let branch = self.settled_branch(at, contract, &params, internal)?;
                // A free function has no enclosing class, so a relative type cannot appear in a
                // branch.
                self.held_of_settled(at, branch, &params, None)
            }
        }
    }

    /// What a class with arguments -- or any of the alternatives written beside it -- is for this
    /// call, filled with what the call's arguments resolved to.
    ///
    /// An alternative whose arguments break one of its templates' bounds is one the call cannot
    /// make, and is dropped: Eloquent's `map()` returns `static<TKey, TMapValue>` only when the
    /// callback made models -- `TModel of Model` -- and a base collection otherwise, so a callback
    /// building arrays leaves `Support\Collection<int, array{...}>` and nothing else. Kept, the
    /// union read every `->get()->map(fn () => [...])` as a collection of models too, and a
    /// What a call's argument fills a class's slot with: its kind where it was a value, which is
    /// PHPStan's `generalizeInferredTemplateType` -- `Bag::make([1])` is a `Bag<int, int>`, and a
    /// `Bag<int, 1>` refused the `push(2)` after it. See `generalized`.
    ///
    /// Kept as the value where the template is bounded by a scalar, PHPStan's exception: psl's
    /// `literal_scalar('PENDING')` declares `@template T of string|int|float|bool` precisely so that
    /// the value survives. The bound of a method's template is not kept, but where the parameter is
    /// the template outright its native hint states that bound, and a scalar one is the tell.
    fn as_a_class_argument(
        &self,
        at: &CallFacts<'_>,
        branch: &phrost_sema::ReturnBranch,
        params: &[phrost_sema::ParamRow],
        held: Held,
    ) -> Held {
        let hinted_scalar = match branch {
            phrost_sema::ReturnBranch::ArgumentType { parameter, .. } => params
                .get(usize::from(*parameter))
                .and_then(|param| param.ty)
                .is_some_and(|ty| self.is_scalar_hint(ty)),
            _ => false,
        };
        match hinted_scalar {
            true => held,
            false => self.generalized(at.hir, held),
        }
    }

    /// Whether a native hint admits scalars and nothing else: `string`, `int|string`,
    /// `string|int|float|bool`, with or without a null.
    fn is_scalar_hint(&self, ty: phrost_ty::TypeId) -> bool {
        let types = self.skeleton.types();
        match types.get(ty) {
            phrost_ty::TypeRef::Builtin(kind) => {
                kind.is_string()
                    || matches!(
                        kind,
                        phrost_model::BuiltinTy::Int
                            | phrost_model::BuiltinTy::Float
                            | phrost_model::BuiltinTy::Bool
                            | phrost_model::BuiltinTy::True
                            | phrost_model::BuiltinTy::False
                    )
            }
            phrost_ty::TypeRef::Nullable(inner) => self.is_scalar_hint(*inner),
            phrost_ty::TypeRef::Union(operands) => {
                types.operands(*operands).iter().all(|&operand| {
                    matches!(
                        types.get(operand),
                        phrost_ty::TypeRef::Builtin(phrost_model::BuiltinTy::Null)
                    ) || self.is_scalar_hint(operand)
                })
            }
            _ => false,
        }
    }

    /// `prepend([...])` on it as an argument the model half refuses. Only where something is left:
    /// a lone class whose bound is broken is still what the declaration says.
    fn applied_either(
        &self,
        at: &CallFacts<'_>,
        class: phrost_ty::TypeId,
        alternatives: &[phrost_ty::TypeId],
        filled: Vec<Option<Held>>,
        scope: Option<&RelativeScope>,
    ) -> Option<Held> {
        let mut classes = Vec::with_capacity(1 + alternatives.len());
        for &candidate in std::iter::once(&class).chain(alternatives) {
            classes.push(
                self.class_location(self.class_of_stored(candidate, scope)?.as_str())?
                    .fqn,
            );
        }
        if classes.len() > 1 {
            let kept = classes
                .iter()
                .filter(|class| !self.breaks_a_bound(at.hir, class.as_str(), &filled))
                .cloned()
                .collect::<Vec<_>>();
            if !kept.is_empty() {
                classes = kept;
            }
        }
        let mut held = Vec::with_capacity(classes.len());
        for class in classes {
            held.push(self.applied_instance_of(class, filled.clone())?);
        }
        Some(Self::one_of(held))
    }

    /// Whether an argument cannot be what a template of `class` is bounded by: a bound naming a
    /// class, and an argument that is certainly no object. Anything less certain -- `mixed`, a
    /// union, a callable that may be an object -- breaks nothing.
    fn breaks_a_bound(
        &self,
        hir: &phrost_hir::FileHir,
        class: &str,
        filled: &[Option<Held>],
    ) -> bool {
        let Some(templates) = self.class_templates(class) else {
            return false;
        };
        filled.iter().zip(templates).any(|(argument, template)| {
            let (Some(argument), Some(bound)) = (argument, template.bound) else {
                return false;
            };
            self.class_of_stored(bound, None).is_some()
                && matches!(
                    self.kind_of_held(hir, argument),
                    Some(
                        BuiltinTy::Int
                            | BuiltinTy::Float
                            | BuiltinTy::String
                            | BuiltinTy::Bool
                            | BuiltinTy::True
                            | BuiltinTy::False
                            | BuiltinTy::Array
                            | BuiltinTy::Null
                    )
                )
        })
    }

    /// What a conditional `@param-out` leaves in the parameter at `parameter` once this call
    /// returns, when the call settles it.
    ///
    /// The chain is settled exactly as a returned one is, so `preg_match($p, $s, $m,
    /// PREG_OFFSET_CAPTURE)` picks its branch by the same reading `preg_split(..., A | B)` does.
    /// `None` where the contract is about another parameter or a link is left unsettled: the
    /// parameter's out type is then the union of the branches, which is what the declaration says.
    pub(crate) fn written_back_by_contract(
        &self,
        contract: &phrost_sema::Contract,
        params: &[phrost_sema::ParamRow],
        parameter: usize,
        at: &CallFacts<'_>,
    ) -> Option<Held> {
        let phrost_sema::Contract::WrittenBack {
            parameter: written,
            cases,
            otherwise,
        } = contract
        else {
            return None;
        };
        (usize::from(*written) == parameter).then_some(())?;
        let branches = self.chain_settled(at, params, cases, otherwise, None)?;
        self.held_of_settled(at, Settled::of(branches), params, None)
    }
}
