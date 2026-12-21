//! Reading what a call returns from what it was handed: an argument, a key, a name a method is
//! "named after", a catalog, a function's text. These are the contract readers that start from the
//! call's own operands rather than from a declaration's branches.

use super::*;

impl IndexView<'_> {
    /// The branch of a method's declared union that a call leaving an argument out settles.
    ///
    /// The class-valued sibling of the chain contract, for the shape where what decides is the call
    /// itself rather than an earlier link of the chain. `\Drupal::classResolver()`
    /// declares `ClassResolverInterface|object` because the one method is two -- bare it hands back
    /// the resolver, with a class name it hands back an instance of that class -- and the union that
    /// covers both says nothing about either.
    ///
    /// # Why this cannot claim a type the declaration does not mention
    ///
    /// [`Self::declares_return_operand`] is the whole of it. The branch a framework names is looked
    /// up among the operands of the method's *own* declared return type, and a name that is not one
    /// of them answers nothing. So this is a selector over what the declaration already wrote, and a
    /// wrong entry in a provider's list misses an answer rather than inventing one -- which is the
    /// property every other contract at that seam has and the reason they are safe.
    ///
    /// It also means the contract disarms itself when the framework's signature changes under it:
    /// a `classResolver()` that one day declares a single class stops matching, silently, in the
    /// direction that says nothing rather than the one that says something false.
    ///
    /// Gated on the method name first -- a scan of the handful of short strings a framework
    /// contributes -- so every other call on every other receiver pays that and nothing more. Then
    /// the arity, then the hierarchy climb, then the operand walk, which is the order their cost
    /// runs in.
    ///
    /// `arity` is a closure for that ordering and no other reason: reading it off an expression is a
    /// lookup into the file's HIR, and every method call on every path through here would pay it for
    /// a table that is empty in every project with no framework. It answers `None` for a reader that
    /// could not tell how many arguments were written, and then nothing fires -- an unknown call
    /// shape is not a call that wrote none.
    pub(crate) fn returned_by_default(
        &self,
        class_fqn: &str,
        method: &str,
        arity: impl FnOnce() -> Option<u16>,
    ) -> Option<Held> {
        let branches = self.skeleton.returns().defaulted_branches(method);
        if branches.is_empty() {
            return None;
        }
        let arity = arity()?;
        let branch = branches.iter().find(|branch| {
            arity <= branch.unless_given
                && (class_fqn.eq_ignore_ascii_case(&branch.class)
                    || self.descends_from(class_fqn, &branch.class, HIERARCHY_DEPTH))
        })?;
        if !self.declares_return_operand(class_fqn, method, &branch.then) {
            return None;
        }
        // A builtin branch is the builtin: `Url::toString()` is declared `string|GeneratedUrl`, and
        // called bare it is the string.
        if let Some(builtin) = BuiltinTy::from_name(&branch.then) {
            return Some(Held::Builtin(builtin));
        }
        // Through the index rather than straight to the name, for the reason
        // [`Self::returned_from_argument`] gives: a `Held` for a class with no declaration would
        // report every member of it as missing.
        Some(Held::Class(self.class_location(&branch.then)?.fqn))
    }

    /// The part of `held` a parameter's native type takes, or nothing when it takes none of it.
    ///
    /// A plain kind -- `array $arrays` -- keeps what is of that kind, the way `is_array()` would:
    /// `array_merge($events, $more)` over a `getParameter()` that may be a `bool` or a `string` is
    /// an array whatever was passed, since anything else throws. Any other native type keeps the
    /// value and takes off only the null or `false` it refuses. No native type keeps it all.
    pub(crate) fn what_the_parameter_takes(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        parameter: u16,
        held: Held,
    ) -> Option<Held> {
        let Some(native) = params
            .get(usize::from(parameter))
            .and_then(|param| param.ty)
        else {
            return Some(held);
        };
        if let phrost_ty::TypeRef::Builtin(
            kind @ (BuiltinTy::Array
            | BuiltinTy::String
            | BuiltinTy::Int
            | BuiltinTy::Float
            | BuiltinTy::Object),
        ) = *self.skeleton.types().get(native)
        {
            return Some(self.of_kind(at.offset, at.hir, held, kind, true, true));
        }
        let held = match self.type_admits(native, BuiltinTy::Null) {
            true => held,
            false => self.without_null(held)?,
        };
        match self.type_admits(native, BuiltinTy::False) {
            true => Some(held),
            false => self.without_false(held),
        }
    }

    /// Whether a method's declared return type is a union that lists `named` among its operands.
    ///
    /// The check that keeps [`Self::returned_by_default`] a selector. A union and nothing else: a
    /// single declared class is already the answer and needs no contract, and a nullable or an
    /// intersection is a shape whose branches are not alternatives a call picks between -- declining
    /// there leaves the declaration standing, which is the safe direction.
    fn declares_return_operand(&self, class_fqn: &str, method: &str, named: &str) -> bool {
        let table = self.members(class_fqn);
        let Some(member) = table.find(MemberKind::Method, method) else {
            return false;
        };
        let Some(declared) = self.declared_ty(&member.row) else {
            return false;
        };
        let phrost_ty::TypeRef::Union(operands) = *self.skeleton.types().get(declared) else {
            return false;
        };
        let builtin = BuiltinTy::from_name(named);
        self.skeleton
            .types()
            .operands(operands)
            .iter()
            .any(|&operand| match builtin {
                Some(builtin) => matches!(
                    self.skeleton.types().get(operand),
                    phrost_ty::TypeRef::Builtin(written) if *written == builtin
                ),
                None => self
                    .class_of_stored(operand, None)
                    .is_some_and(|class| class.as_str().eq_ignore_ascii_case(named)),
            })
    }

    /// What a call's first argument says it returns, by whichever contract a framework gave the
    /// method: a catalog the argument is a key of, or an input the receiver's class declares.
    pub(crate) fn returned_from_argument(
        &self,
        class_fqn: &str,
        method: &str,
        argument: Option<&str>,
    ) -> Option<Held> {
        self.returned_from_catalog_argument(class_fqn, method, argument)
            .or_else(|| self.returned_from_declared_input(class_fqn, method, argument?))
    }

    /// What an input the receiver's class declares holds: Laravel's `$this->argument('user')` is a
    /// string when the command's `$signature` writes `{user}`, where the method declares every
    /// scalar there is.
    ///
    /// Read from the file being analysed, which is where the declaration and the reads both are: a
    /// command's `handle()` sits beside its signature. A class declared in another file is not asked
    /// about -- the declaration's answer stands -- which is a missing answer and not a wrong one.
    /// The method name is the gate, then the class in this file, then the declaration's text, and the
    /// hierarchy last, as for the catalog.
    fn returned_from_declared_input(
        &self,
        class_fqn: &str,
        method: &str,
        argument: &str,
    ) -> Option<Held> {
        let contracts = self.skeleton.returns();
        let mut rules = contracts
            .declared_inputs()
            .iter()
            .filter_map(|rule| Some((rule, rule.prefix_read_by(method)?)))
            .peekable();
        rules.peek()?;
        let open = self.current()?;
        let hir = open.hir();
        let class = hir.classes().find_map(|(id, _)| {
            open.scope()
                .symbol_of(phrost_defmap::DeclarationSource::Class(id))
                .filter(|symbol| symbol.fqn.as_str().eq_ignore_ascii_case(class_fqn))
                .map(|_| id)
        })?;
        rules.find_map(|(rule, prefix)| {
            let declared = hir
                .kept_texts()
                .iter()
                .find(|kept| kept.class == class && kept.property.as_str() == &*rule.property)?;
            let wanted = format!("{prefix}{argument}");
            let shape = (rule.parse)(&declared.text)
                .into_iter()
                .find(|input| input.name == wanted)?
                .shape;
            (class_fqn.eq_ignore_ascii_case(&rule.class)
                || self.descends_from(class_fqn, &rule.class, HIERARCHY_DEPTH))
            .then(|| Self::held_of_shape(shape))
        })
    }

    /// A [`phrost_model::ValueShape`] as the value it describes.
    fn held_of_shape(shape: phrost_model::ValueShape) -> Held {
        let one = Held::Builtin(shape.builtin);
        let one = match shape.nullable {
            true => Self::nullable(one),
            false => one,
        };
        match shape.list {
            true => Held::ListOf(Box::new(one)),
            false => one,
        }
    }

    /// The class a call's first argument names, when a framework bound that method to a catalog.
    ///
    /// `\Drupal::service('application.manager')` declares `mixed` and returns whatever the container
    /// was told to build; the id is the only thing that says which. So the argument is looked up in
    /// the catalog the binding names, and what comes back is a class like any other.
    ///
    /// `None` means the override does not apply -- there is no binding for this method, the argument
    /// was not a literal, or the catalog has no such key -- and the caller then asks what the
    /// declaration says. That is not a retry after a failure: a binding that does not match is a
    /// question that was never asked, and `getStorage()` still declares a useful type for an id
    /// nothing registered.
    ///
    /// Three gates, in the order their cost was measured. The literal has to be there at all; then
    /// the method has to be bound, which is a scan of a handful of short names; then the literal has
    /// to *be* a key, which is one hash.
    ///
    /// The hierarchy is checked last, and that ordering is the whole of why this is affordable.
    /// `get` is among the commonest method names in a Drupal project -- config, form state, and every
    /// field list have one -- so asking "does this receiver descend from the container interface"
    /// first meant a sixteen-level climb on `$config->get('foo')`, and diagnostics on a large file
    /// grew by a third. Asking whether `foo` is a registered service id first settles almost every
    /// one of them with a failed hash lookup.
    fn returned_from_catalog_argument(
        &self,
        class_fqn: &str,
        method: &str,
        argument: Option<&str>,
    ) -> Option<Held> {
        let argument = argument?;
        let contracts = self.skeleton.returns();

        let named = contracts
            .argument_bindings(method)
            .iter()
            // One that asks whether the key is there answers yes or no, not what the key names.
            .filter(|binding| !binding.asks)
            .filter_map(|binding| {
                let applies = || {
                    class_fqn.eq_ignore_ascii_case(&binding.class)
                        || self.descends_from(class_fqn, &binding.class, HIERARCHY_DEPTH)
                };
                // A key names a class or holds a value, and a catalog is one kind or the other: a
                // service id names the class the container builds, a container *parameter* holds a
                // value whose shape its YAML says -- and `getParameter()` can only declare
                // `array|bool|string|int|float|\UnitEnum|null`, because a signature cannot say
                // which parameter it is being asked about.
                if let Some(class) = contracts.catalog_class(&binding.catalog, argument) {
                    return applies().then(|| Named::Class(class.to_owned()));
                }
                let shape = contracts
                    .catalog_shape_of(&binding.catalog, argument)
                    .or_else(|| contracts.unlisted_shape(&binding.catalog, argument))?;
                applies().then_some(Named::Shape(shape))
            })
            .next()?;

        match named {
            // Through the catalog rather than straight to a name, because a catalog may name a class
            // the index does not have -- a service pointing at a class its module deleted -- and a
            // `Held` for a class with no declaration would report every member of it as missing.
            Named::Class(class) => Some(Held::Class(self.class_location(&class)?.fqn)),
            Named::Shape(shape) => Some(Held::Builtin(shape)),
        }
    }

    /// The class a fixed catalog key names, for a method a framework bound to one: Laravel's
    /// `$request->user()` and a guard's `user()`, which `config/auth.php` decides.
    ///
    /// The method name is the gate, then the key -- which a project without the configuration never
    /// filed -- and the hierarchy last, as for [`Self::returned_from_argument`].
    pub(crate) fn returned_by_key(&self, class_fqn: &str, method: &str) -> Option<Held> {
        let contracts = self.skeleton.returns();
        let (class, nullable) = contracts.keyed_returns(method).iter().find_map(|rule| {
            let class = contracts.catalog_class(&rule.catalog, &rule.key)?;
            (class_fqn.eq_ignore_ascii_case(&rule.class)
                || self.descends_from(class_fqn, &rule.class, HIERARCHY_DEPTH))
            .then_some((class, rule.nullable))
        })?;
        let held = Held::Class(self.class_location(class)?.fqn);
        Some(match nullable {
            true => Self::nullable(held),
            false => held,
        })
    }

    /// The class a static method hands back by the name of the class it was called on: Laravel's
    /// `Contact::factory()`, which is the factory `Factory::resolveFactoryName()` finds -- see the
    /// seam's `NamedAfterCaller`.
    ///
    /// Only where nothing else says. A template the class's `@use` filled is what the declaration
    /// answers with, and a member below the rule's class that names the class itself (`newFactory()`)
    /// is what the runtime asks first. The method name is the gate, then the hierarchy, then the
    /// name -- and the class has to be one the index holds, or the declaration stands.
    pub(crate) fn returned_named_after(&self, class_fqn: &str, method: &str) -> Option<Held> {
        let contracts = self.skeleton.returns();
        let rule = contracts
            .named_after()
            .iter()
            .find(|rule| rule.method.eq_ignore_ascii_case(method))?;
        if !self.descends_from(class_fqn, &rule.class, HIERARCHY_DEPTH) {
            return None;
        }
        let members = self.members(class_fqn);
        let overridden = rule.unless.iter().any(|name| {
            [MemberKind::Method, MemberKind::Property]
                .into_iter()
                .filter_map(|kind| members.find(kind, name))
                .any(|member| {
                    !matches!(&member.provenance, MemberProvenance::Trait(from)
                        if from.as_str().eq_ignore_ascii_case(&rule.class))
                })
        });
        if overridden || self.writes_arguments_for(class_fqn, &rule.class) {
            return None;
        }
        let namespace = self
            .skeleton
            .namespace_of_directory(&rule.app_directory)
            .unwrap_or(&rule.default_namespace);
        let named = (rule.name)(self.class_location(class_fqn)?.fqn.as_str(), namespace);
        Some(Held::Class(self.class_location(&named)?.fqn))
    }

    /// Whether `class_fqn` or a class above it wrote arguments for `ancestor` in a supertype tag.
    fn writes_arguments_for(&self, class_fqn: &str, ancestor: &str) -> bool {
        let mut class = class_fqn.to_owned();
        for _ in 0..HIERARCHY_DEPTH {
            if !self.written_arguments_for(&class, ancestor).is_empty() {
                return true;
            }
            let Some(parent) = self
                .class_header(&class)
                .and_then(|header| header.extends.first().cloned())
            else {
                return false;
            };
            class = parent.as_str().to_owned();
        }
        false
    }

    /// The class a free function's argument names, when a framework bound the function to a
    /// catalog: Laravel's `app('router')`, which declares `mixed` for every alias it is handed.
    ///
    /// The function's half of [`Self::returned_from_argument`], and gated the same way: a binding for
    /// the name first, which almost no function has, then the literal, then the key.
    pub(crate) fn returned_from_function_argument(
        &self,
        function: &str,
        arguments: &[phrost_hir::body::LiteralArgument],
    ) -> Option<Held> {
        self.named_by_function_argument(function, |at| {
            arguments
                .iter()
                .find(|argument| argument.position == at)
                .map(|argument| argument.value.as_str())
        })
    }

    /// The same, for a call read off the text of a chain being typed: `app('router')->`.
    pub(crate) fn returned_from_function_text(
        &self,
        function: &str,
        arguments: &[Box<str>],
    ) -> Option<Held> {
        self.named_by_function_argument(function, |at| unquoted(arguments.get(usize::from(at))?))
    }

    /// What a free function's contract answers for a call read as text: the class one argument
    /// names as `Foo::class`, or the branch a left-out argument's default settles.
    ///
    /// The completion chain's half of what [`Self::returned_by_function_contract`] does for a call
    /// expression. `app(Signup::class)->` and `app()->` are statements still being typed, so there
    /// is no call node, and the contract went unread: the root fell to the declared return -- the
    /// union of every branch, `mixed` among them -- and nothing was offered where goto, reading the
    /// finished statement, went straight to the method.
    ///
    /// Only what text settles: a class constant names a class and is not null, a missing argument
    /// is its default, and the word `null` is null. Anything else -- a variable where the class
    /// goes -- leaves the declaration standing.
    pub(crate) fn returned_from_written_call_contract(
        &self,
        offset: phrost_model::TextSize,
        function: &str,
        arguments: &[Box<str>],
    ) -> Option<Held> {
        let named = |position: u16| {
            let written = arguments.get(usize::from(position))?;
            let written = written.strip_suffix("::class").unwrap_or(written);
            self.written_class(offset, written)
        };
        let holds = |argument: u16, test: &phrost_sema::ConditionTest, by_default: Option<bool>| {
            let Some(written) = arguments.get(usize::from(argument)) else {
                return by_default;
            };
            let names_a_class = written.ends_with("::class") && named(argument).is_some();
            match test {
                phrost_sema::ConditionTest::ClassString(_) => names_a_class.then_some(true),
                phrost_sema::ConditionTest::Null if names_a_class => Some(false),
                phrost_sema::ConditionTest::Null => {
                    written.eq_ignore_ascii_case("null").then_some(true)
                }
                _ => None,
            }
        };
        let branch = |branch: &phrost_sema::ReturnBranch| match branch {
            phrost_sema::ReturnBranch::ArgumentClass(position) => {
                Some(Held::Class(named(*position)?))
            }
            phrost_sema::ReturnBranch::Ty(ty) if self.names_something_real(*ty) => {
                Some(Held::Stored {
                    ty: *ty,
                    scope: None,
                })
            }
            _ => None,
        };
        match self.function_contract(function)? {
            phrost_sema::Contract::ReturnsArgumentClass {
                parameter,
                absent,
                many,
                ..
            } => Some(Shape::of(*absent, *many).around(Held::Class(named(*parameter)?))),
            phrost_sema::Contract::ConditionalReturn {
                argument,
                test,
                then,
                otherwise,
                by_default,
            } => branch(match holds(*argument, test, *by_default)? {
                true => then,
                false => otherwise,
            }),
            phrost_sema::Contract::TestChain { cases, otherwise } => {
                for case in cases {
                    if holds(case.argument, &case.test, case.by_default)? != case.negated {
                        return branch(&case.then);
                    }
                }
                branch(otherwise)
            }
            _ => None,
        }
    }

    fn named_by_function_argument<'k>(
        &self,
        function: &str,
        key_at: impl FnOnce(u16) -> Option<&'k str>,
    ) -> Option<Held> {
        let contracts = self.skeleton.returns();
        let binding = contracts.function_argument_binding(function)?;
        let key = key_at(binding.at)?;
        // A key names a class or holds a value, as for the method's half -- and a catalog listing
        // only the keys that hold something else says what every other literal holds.
        if let Some(class) = contracts.catalog_class(&binding.catalog, key) {
            // Through the index, for the reason the method's half gives: a catalog may name a class
            // nothing declares.
            return Some(Held::Class(self.class_location(class)?.fqn));
        }
        contracts
            .catalog_shape_of(&binding.catalog, key)
            .or_else(|| contracts.unlisted_shape(&binding.catalog, key))
            .map(Held::Builtin)
    }

    /// What a factory returns for a call the text was read from.
    ///
    /// The same two claims [`Self::returned_class_named_by_argument`] and
    /// [`Self::returned_by_method_contract`] read, from strings rather than from lowered arguments: a
    /// chain has no expression behind it, so the position is all there is to match the declaration's
    /// against. Both from one lookup, because a member carries one contract.
    ///
    /// Only what a *string* settles. A slot bound to an argument's type has nothing to read here --
    /// the statement being typed does not parse -- and the class's own template bound stands in for
    /// it, exactly as it does for an argument the call left out.
    pub(crate) fn returned_class_written(
        &self,
        offset: phrost_model::TextSize,
        class_fqn: &str,
        method: &str,
        arguments: &[Option<Box<str>>],
    ) -> Option<Held> {
        self.returned_class_naming(class_fqn, method, |position| {
            let written = arguments.get(usize::from(position))?.as_deref()?;
            self.written_class(offset, written)
        })
    }

    /// The same, for the first argument of a chain a body returned, already resolved to a class at
    /// ingest -- see `ReturnedKey::Class`. The class has to be one the index holds, for the reason
    /// [`Self::returned_from_argument`] gives.
    pub(crate) fn returned_class_for(
        &self,
        class_fqn: &str,
        method: &str,
        named: &str,
    ) -> Option<Held> {
        self.returned_class_naming(class_fqn, method, |position| {
            (position == 0).then_some(())?;
            Some(self.class_location(named)?.fqn)
        })
    }

    /// What a factory returns when `name_at` says which class each argument position names.
    fn returned_class_naming(
        &self,
        class_fqn: &str,
        method: &str,
        name_at: impl Fn(u16) -> Option<Name>,
    ) -> Option<Held> {
        let named = |position: u16| Some(Held::Class(name_at(position)?));
        let table = self.members(class_fqn);
        let entry = table.find(MemberKind::Method, method)?;
        // One class only: a factory naming the class it builds has no alternatives to choose
        // between, and reading the first of several would be narrower than the declaration.
        if let Some(phrost_sema::Contract::ReturnsApplied {
            class,
            arguments: slots,
            many,
            alternatives,
        }) = entry.row.contract.as_deref()
            && alternatives.is_empty()
        {
            let filled = slots
                .iter()
                .map(|slot| match slot {
                    phrost_sema::ReturnBranch::ArgumentClass(position) => named(*position),
                    _ => None,
                })
                .collect();
            return self
                .applied_instance(*class, filled)
                .map(|held| Shape::of(None, *many).around(held));
        }
        let (position, shape, beside) = self.argument_naming_the_class(class_fqn, method, entry)?;
        Some(shape.around(self.beside_the_declared_return(entry, beside, named(position)?)))
    }

    /// The class a factory returns, when the call named it.
    ///
    /// `$container->get(Repo::class)` and `$this->createMock(Repo::class)`: the declaration says
    /// `@return T` and only the call says what `T` is. The name is resolved against the imports of
    /// the file that wrote it, which is where the argument was written.
    ///
    /// Through the index rather than straight to the name, for the reason
    /// [`Self::returned_from_argument`] gives: a `Held` for a class with no declaration would report
    /// every member of it as missing.
    pub(crate) fn returned_class_named_by_argument(
        &self,
        offset: phrost_model::TextSize,
        class_fqn: &str,
        method: &str,
        arguments: &[phrost_hir::body::LiteralArgument],
    ) -> Option<Held> {
        let table = self.members(class_fqn);
        let entry = table.find(MemberKind::Method, method)?;
        let (parameter, shape, beside) =
            self.argument_naming_the_class(class_fqn, method, entry)?;
        // The position the declaration named, and only that one -- unless the parameter is variadic,
        // where every argument from there on fills it and the result is one of them. A literal at
        // any other position is some other argument, and reading it would name the wrong class
        // rather than none.
        let named = arguments_from(arguments, &entry.row.params, parameter)
            .into_iter()
            // `f(null)` writes a literal that is not a name. PHP reserves the three keywords, so
            // nothing can declare a class one of them would resolve to -- but a contract that says
            // "this argument names a class" should say so, rather than rely on the lookup failing.
            .filter(|argument| argument.kind == phrost_hir::body::ArgumentLiteral::Text)
            .filter_map(|argument| self.written_class(offset, argument.value.as_str()))
            .map(Held::Class)
            .collect::<Vec<_>>();
        // The null the tag wrote goes back on the outside. `class-string<T>` says which class and
        // nothing about whether one was found, so `@return ?T` -- `NodeFinder::findFirstInstanceOf`
        // -- is that class with the declaration's own null over it.
        let named = (!named.is_empty()).then(|| Self::one_of(named))?;
        Some(shape.around(self.beside_the_declared_return(entry, beside, named)))
    }

    /// Which argument names the class a call returns, when something says one does.
    ///
    /// Two sources of a single claim. A declaration can state it itself -- `@return T` bound to a
    /// `class-string<T>` parameter -- and for library code that writes docblocks that is the whole
    /// of it. A framework can state it for a declaration that does not: Drupal's class resolver
    /// takes a class name, hands back an instance of it, declares `object`, and says the rest only
    /// in prose. Same claim, so the same reader answers it and the same code decides what is silence.
    ///
    /// The contributed half carries a gate the declared half does not need, because the two are
    /// trusted for different reasons: a `@return T` is the author of the method speaking about their
    /// own method, and a contributed rule is a list in this repository speaking about somebody
    /// else's. See [`Self::declares_only_an_object`].
    ///
    /// Gated on the method name first -- a scan of the handful of short strings a framework
    /// contributes, empty in every project with no framework -- then the hierarchy, then the
    /// declaration. That is the order their cost runs in.
    fn argument_naming_the_class(
        &self,
        class_fqn: &str,
        method: &str,
        entry: &phrost_sema::ResolvedMember,
    ) -> Option<(u16, Shape, bool)> {
        if let Some(phrost_sema::Contract::ReturnsArgumentClass {
            parameter,
            absent,
            many,
            beside,
        }) = entry.row.contract.as_deref()
        {
            return Some((*parameter, Shape::of(*absent, *many), *beside));
        }

        let contributed = self.skeleton.returns().argument_class_returns(method);
        if contributed.is_empty() {
            return None;
        }
        let rule = contributed.iter().find(|rule| {
            class_fqn.eq_ignore_ascii_case(&rule.class)
                || self.descends_from(class_fqn, &rule.class, HIERARCHY_DEPTH)
        })?;
        // A contributed rule states a position and never a null: it describes a factory whose
        // declaration says `object`, and there is no tag beside it to have written one.
        // A contributed rule states a position and nothing else: the declaration it describes says
        // `object`, so there is no second half to compose with.
        self.declares_only_an_object(class_fqn, method, entry)
            .then_some((rule.argument, Shape::default(), false))
    }
}
