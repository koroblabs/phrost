//! Containers, keys and callables inside a contract: what a receiver supplied for a template, how a
//! key or element is held, and which values may be called and what a callable returns.

use super::*;

impl IndexView<'_> {
    /// What the receiver supplied for a branch that names one of the declaring class's templates.
    ///
    /// `None` when the branch names no template, or when nothing -- the receiver's arguments, an
    /// `@extends` between the two, the template's bound -- says what it is; both mean the same to the
    /// caller: the branch stands as written.
    ///
    /// A receiver written without arguments still asks the other two. It returned early here, so
    /// `$country->posts()->find(1)` on a relation built in an untyped body read `?TRelatedModel`
    /// while `->first()` beside it, a plain `@return`, fell to the bound.
    ///
    /// The declaring class comes from the scope the branch was resolved in, which is the only thing
    /// here that knows *whose* templates to look for: a `@return T` on an inherited method is the
    /// interface's `T`, not the class's.
    pub(crate) fn supplied_for_branch(
        &self,
        at: &CallFacts<'_>,
        scope: &Option<RelativeScope>,
        ty: phrost_ty::TypeId,
    ) -> Option<Held> {
        let scope = scope.as_ref()?;
        let called = scope.called.as_str();
        let owner = scope.declaring.as_str();
        // An intersection is one claim per operand, and a `Held` can carry that where the type table
        // cannot: rebuilding an interned type needs it open for writing, and `Held::AllOf` needs
        // nothing. `@return MockObject&T` on PHPUnit's mock builder is the shape -- the value really
        // is both, and reading only the half that resolves loses whichever one the call is about.
        if let phrost_ty::TypeRef::Intersection(parts) = self.skeleton.types().get(ty) {
            let parts = self.skeleton.types().operands(*parts).to_vec();
            let mut substituted = false;
            let mut held = Vec::with_capacity(parts.len());
            for part in parts {
                match self.supplied_for_branch(at, &Some(scope.clone()), part) {
                    Some(part) => {
                        substituted = true;
                        held.push(part);
                    }
                    // A real class stands as the declaration wrote it.
                    None => held.push(self.canonical_held(part)),
                }
            }
            // Nothing was a template, so the intersection is what it always was and the caller's own
            // reading of it is the better one.
            return substituted.then(|| Self::all_of(held));
        }
        // The ladder a plain `@return` goes through, so a branch and a declaration can never
        // disagree about one template -- `?T` under a null included.
        let supplied = match self.declared_through(called, owner, ty, at.receiver, scope) {
            super::super::Declared::Held(held) => held,
            super::super::Declared::Type {
                ty: found,
                nullable,
            } if found != ty || nullable => {
                let held = self.canonical_held(found);
                match nullable {
                    true => Self::nullable(held),
                    false => held,
                }
            }
            super::super::Declared::Type { .. } | super::super::Declared::Unbound => return None,
        };
        // Both paths, because the receiver's own argument arrives however the property that declared
        // it was written -- `@var InputBag<string>` is an interned `string` and the `''` beside it at
        // the call is a `Held::Builtin`, and two spellings of one value do not fold.
        Some(match supplied {
            // Canonical where that loses nothing. A relative word keeps the scope it was resolved
            // in: `Model::all()` is a `Collection<int, static>` meaning the class it was called on,
            // and folded without its scope `->first()` answered a `static` of nothing.
            Held::Stored { ty, scope } => match self.skeleton.types().get(ty) {
                phrost_ty::TypeRef::Relative(_) => Held::Stored { ty, scope },
                _ => self.canonical_held(ty),
            },
            Held::Written(id) => match at.hir.type_ref(id) {
                phrost_hir::TypeRefData::Builtin(builtin) => Held::Builtin(*builtin),
                _ => Held::Written(id),
            },
            held => held,
        })
    }

    /// An interned type as the [`Held`] a reader would have built for it directly.
    ///
    /// A `Held::Stored` of `string` and a `Held::Builtin(String)` are the same value, and until one of
    /// them is chosen they compare unequal -- so `string|string` survives the union constructor's
    /// repeat fold and reaches a tooltip. The same three-spellings rule this codebase keeps meeting,
    /// applied where a new `Held` is built rather than at every reader that compares two.
    fn canonical_held(&self, ty: phrost_ty::TypeId) -> Held {
        match self.skeleton.types().get(ty) {
            phrost_ty::TypeRef::Builtin(builtin) => Held::Builtin(*builtin),
            phrost_ty::TypeRef::Named(_) => match self.class_of_stored(ty, None) {
                Some(class) => Held::Class(class),
                None => Held::Stored { ty, scope: None },
            },
            _ => Held::Stored { ty, scope: None },
        }
    }

    /// What keys a container built from `keys`' elements: every slot of that argument at once, as
    /// PHP stores it, or any key where nothing is known about what it holds. `skips` is
    /// `array_flip`'s rule, which drops what it cannot store rather than converting it.
    pub(crate) fn keyed_by_what_holds(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        keys: u16,
        skips: bool,
    ) -> Held {
        self.argument_held(at, params, keys)
            .and_then(|keys| self.value_contained(at.offset, at.hir, &keys))
            .and_then(|held| self.stored_as_key(at, held, skips))
            .unwrap_or_else(Self::any_key)
    }

    /// A value as `array_combine` and `array_fill_keys` store it once it is a key, run against PHP
    /// 8.6 to check: anything that is not an integer becomes a string first, and a string holding a
    /// number becomes that integer -- so `true` is `1`, `false` and `null` are `''`, and a float is
    /// whichever its text is (`'1.5'`, but `2`). Not the rule an array literal's key follows, which
    /// truncates a float. A numeric string no type here can tell apart, which is why a string key
    /// built this way is not one `impossible-key` trusts. With `skips`, `array_flip`'s rule: what is
    /// not an integer or a string is left out with a warning, and stores nothing.
    ///
    /// Nothing, where nothing is stored; any key, for what is not a scalar at all.
    fn stored_as_key(&self, at: &CallFacts<'_>, held: Held, skips: bool) -> Option<Held> {
        use phrost_model::BuiltinTy as B;
        let string = || Held::Builtin(B::String);
        if let Some(operands) = self.union_operands(at.offset, at.hir, &held) {
            let stored = operands
                .into_iter()
                .filter_map(|operand| self.stored_as_key(at, operand.held, skips))
                .collect::<Vec<_>>();
            return (!stored.is_empty()).then(|| Self::one_of(stored));
        }
        // A null in any of its spellings -- a `?string` written or stored is no union to take
        // apart, and its kind reads as the string -- is the empty string, or nothing for
        // `array_flip`.
        if self.takes_a_null_off(&held) {
            let inner = self
                .without_null(held)
                .and_then(|inner| self.stored_as_key(at, inner, skips));
            return match skips {
                true => inner,
                false => Some(Self::one_of(inner.into_iter().chain([string()]).collect())),
            };
        }
        match self.kind_of_held(at.hir, &held) {
            Some(B::Int) => Some(held),
            Some(kind) if kind.is_string() => Some(held),
            Some(B::Float | B::Bool | B::True | B::False | B::Null) if skips => None,
            Some(B::True) => Some(Held::Builtin(B::Int)),
            Some(B::False | B::Null) => Some(string()),
            _ => Some(Self::any_key()),
        }
    }

    /// What `K of array-key` promises: an `int` or a `string`.
    pub(crate) fn any_key() -> Held {
        Self::one_of(vec![
            Held::Builtin(phrost_model::BuiltinTy::Int),
            Held::Builtin(phrost_model::BuiltinTy::String),
        ])
    }

    /// Whether another parameter of the same type as `parameter` was handed an argument -- `array_replace_recursive(array<K, V> $array, array<K, V> ...$replacements)` --
    /// so that what comes back is made of both.
    pub(crate) fn combined_with_another(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        parameter: u16,
    ) -> bool {
        let types = self.skeleton.types();
        let Some(mine) = params
            .get(usize::from(parameter))
            .and_then(|param| param.effective_ty(types))
        else {
            return false;
        };
        params.iter().enumerate().any(|(other, param)| {
            u16::try_from(other).is_ok_and(|other| {
                other != parameter
                    && param.effective_ty(types) == Some(mine)
                    && !at.written_arguments_from(params, other).is_empty()
            })
        })
    }

    /// Whether the parameter at `parameter` is an array or an iterable, in its docblock or its
    /// hint -- what a function may reshape rather than hand back.
    pub(crate) fn is_a_container(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        parameter: u16,
    ) -> bool {
        let Some(param) = params.get(usize::from(parameter)) else {
            return false;
        };
        [param.doc_ty, param.ty].into_iter().flatten().any(|ty| {
            matches!(
                self.kind_of_held(at.hir, &Held::Stored { ty, scope: None }),
                Some(BuiltinTy::Array | BuiltinTy::Iterable)
            )
        })
    }

    /// A record as the container it is when nothing is read by key: keyed by what its keys are and
    /// holding every value it holds. A bare `array` where it holds nothing a reader can name.
    pub(crate) fn uniform_container_of(&self, at: &CallFacts<'_>, record: &Held) -> Held {
        let array = Held::Builtin(phrost_model::BuiltinTy::Array);
        let Some(value) = self.value_contained(at.offset, at.hir, record) else {
            return array;
        };
        match self.iteration_key_of_held(at.offset, at.hir, record) {
            Some(key) if self.kind_of_held(at.hir, &key) == Some(phrost_model::BuiltinTy::Int) => {
                Held::ListOf(Box::new(value))
            }
            Some(key) => Held::MapOf {
                key: Box::new(key),
                value: Box::new(value),
            },
            None => array,
        }
    }

    /// Whether a value handed to a parameter that calls a callable may be one: a callable, a
    /// `Closure`, or a union holding either.
    pub(crate) fn may_be_called(&self, at: &CallFacts<'_>, held: &Held) -> bool {
        match held {
            Held::Callable(_) => true,
            Held::OneOf(operands) => operands
                .iter()
                .any(|operand| self.may_be_called(at, operand)),
            Held::Nullable(inner) => self.may_be_called(at, inner),
            // A union written in this file is asked operand by operand, like a declared one.
            Held::Written(id)
                if let phrost_hir::TypeRefData::Union(parts) = at.hir.type_ref(*id) =>
            {
                at.hir
                    .type_ref_list(*parts)
                    .iter()
                    .any(|&part| self.may_be_called(at, &Held::Written(part)))
            }
            // A declared union is one interned type, so its operands are asked one by one too.
            Held::Stored { ty, .. }
                if let phrost_ty::TypeRef::Union(operands) = self.skeleton.types().get(*ty) =>
            {
                self.skeleton
                    .types()
                    .operands(*operands)
                    .iter()
                    .any(|&operand| {
                        self.may_be_called(
                            at,
                            &Held::Stored {
                                ty: operand,
                                scope: None,
                            },
                        )
                    })
            }
            _ => {
                self.kind_of_held(at.hir, held) == Some(BuiltinTy::Callable)
                    || self
                        .class_of_held(at.offset, at.hir, held)
                        .is_some_and(|class| class.as_str().eq_ignore_ascii_case("Closure"))
            }
        }
    }

    /// What invoking a callback that is not a closure literal gives back.
    ///
    /// `$this->convert(...)`, `[$this, 'convert']`, `self::convert(...)`, an invokable object, or a
    /// variable holding any of them: each resolves to a callable carrying its return, the same answer `$callback()`
    /// reads. Only the literal was read here, so `array_map($this->convert(...), $rows)` -- the
    /// spelling PHP 8.1 made for exactly this -- was a list of nothing.
    fn invoked_value(
        &self,
        at: &CallFacts<'_>,
        expr: phrost_hir::ExprId,
    ) -> Option<crate::resolve::Held> {
        if let Some(named) = self.callable_named_by_a_string(at, expr) {
            return Some(named);
        }
        let path = phrost_body::value_path_of(at.hir, expr)?;
        let written_at = at.hir.expr(expr).range().start();
        let held = self.resolve_path(written_at, at.hir, &path, at.budget.checked_sub(1)?)?;
        // An array is called as the `[$object, 'method']` pair it may be, written here or in a
        // variable -- see `invoked_pair`. Asked of an array only, since the pair is read off the
        // path and following a local there is a walk.
        if self.kind_of_held(at.hir, &held) == Some(BuiltinTy::Array) {
            return self.invoked_pair(written_at, at.hir, &path, at.budget);
        }
        // An object is called through its `__invoke`, which is the one callable a value of a class is.
        self.invoked_return(at.hir, &held).or_else(|| {
            let class = self.class_of_held(at.offset, at.hir, &held)?;
            self.member_held(class.as_str(), phrost_sema::MemberKind::Method, "__invoke")
        })
    }

    /// The text a string literal holds, when it holds it at rest: quotes off, and nothing
    /// interpolated into it.
    fn quoted_text(&self, at: &CallFacts<'_>, expr: phrost_hir::ExprId) -> Option<String> {
        let phrost_hir::body::ExprData::Literal {
            kind: phrost_hir::body::LiteralKind::String,
            range,
            ..
        } = at.hir.expr(expr)
        else {
            return None;
        };
        let text = self
            .current()?
            .text()
            .get(usize::from(range.start())..usize::from(range.end()))?;
        let inside = text.get(1..text.len().checked_sub(1)?)?;
        (!inside.is_empty() && !inside.contains('$')).then(|| inside.to_owned())
    }

    /// One column of every row: the field a shape names, or the property an object holds.
    ///
    /// Read off the row's type at the key the call wrote, the same reading `$row['name']` and
    /// `$row->name` get one at a time. A key nothing can name -- a variable, an expression --
    /// reaches every field at once, and a `null` column is the whole row.
    pub(crate) fn column_of(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        parameter: u16,
        column: u16,
    ) -> Option<Held> {
        let rows = self.argument_held(at, params, parameter)?;
        let row = self.value_contained(at.offset, at.hir, &rows)?;
        let written = at.written_argument(params, column)?;
        if matches!(
            at.hir.expr(written),
            phrost_hir::body::ExprData::Literal {
                kind: phrost_hir::body::LiteralKind::Null,
                ..
            }
        ) {
            return Some(row);
        }
        let keys = self.literal_keys(at, written);
        if keys.is_empty() {
            return self
                .shape_values(at.offset, at.hir, &row)
                .or_else(|| self.element_of_held(at.offset, at.hir, &row));
        }
        let class = self.class_of_held(at.offset, at.hir, &row);
        let columns = keys
            .iter()
            .map(|key| match &class {
                Some(class) => {
                    self.member_held(class.as_str(), phrost_sema::MemberKind::Property, key)
                }
                None => self.indexed_of_held(
                    at.offset,
                    at.hir,
                    &row,
                    Some(key),
                    crate::resolve::Subscript::Written,
                ),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self::one_of(columns))
    }

    /// The keys a column argument can be: one literal, or each branch of a ternary between two.
    ///
    /// `array_column($tables, $qualified ? 'schema_qualified_name' : 'name')` is how Laravel picks a
    /// column, and reading it as "any key" answered every field the row has. Empty for anything
    /// else, which is a key nothing here can name.
    fn literal_keys(&self, at: &CallFacts<'_>, written: phrost_hir::ExprId) -> Vec<String> {
        match at.hir.expr(written) {
            phrost_hir::body::ExprData::Conditional {
                then_branch: Some(then),
                else_branch,
                ..
            } => {
                let (then, otherwise) = (
                    self.literal_keys(at, *then),
                    self.literal_keys(at, *else_branch),
                );
                match then.is_empty() || otherwise.is_empty() {
                    true => Vec::new(),
                    false => then.into_iter().chain(otherwise).collect(),
                }
            }
            _ => self.quoted_text(at, written).into_iter().collect(),
        }
    }

    /// What the runtime function a string callback names gives back.
    ///
    /// `array_map('trim', $lines)`, `array_map('intval', $ids)`: the commonest callback PHP has, read
    /// as fully qualified because a string is not affected by the file's `use` statements, and only
    /// where the text is the whole value.
    ///
    /// **Only the runtime's own functions**, whose stubs say what one call on one element returns --
    /// often conditionally. A project's function declares its return for every argument at once:
    /// WordPress's `esc_sql` says `string|array`, "in the same type as supplied", and read for a
    /// string element that made thirteen `implode(', ', array_map('esc_sql', $names))` calls pass
    /// arrays of arrays. A first-class callable or `[$this, 'm']` is the author choosing the
    /// declaration; a string name reaching into the project is not, and answering nothing there
    /// is what it answered before.
    fn callable_named_by_a_string(
        &self,
        at: &CallFacts<'_>,
        expr: phrost_hir::ExprId,
    ) -> Option<crate::resolve::Held> {
        let inside = self.quoted_text(at, expr)?;
        // A single-quoted string doubles nothing but its own quote and a backslash, and a namespace
        // separator is written `\` as often as `\` -- both mean one.
        let name = inside.as_str().replace("\\\\", "\\");
        let name = name.trim_start_matches('\\');
        if name.contains("::") {
            return None;
        }
        let declared = self.function_location(name)?;
        if self
            .skeleton
            .file(declared.file)
            .is_none_or(|file| file.origin() != phrost_model::SourceOrigin::Stub)
        {
            return None;
        }
        Some(crate::resolve::Held::Stored {
            ty: self.function_return(name)?,
            scope: None,
        })
    }

    /// What a closure gives back.
    ///
    /// Its declared return type first -- `fn (Row $r): Item => ...` -- because that is what the
    /// author committed to, and an inferred type must never displace a written one. Failing that,
    /// whatever the body produces: one expression for an arrow function, whose body *is* the
    /// return, and the union of every `return` for a block closure -- see [`crate::closures`] for
    /// why a body settles this and a named function's body does not.
    ///
    /// Asked of a closure written at a call, where the callback's own result is the only place the
    /// caller's element type appears, and of one read as a value, where it is what invoking the
    /// variable holding it gives back.
    pub(crate) fn callback_held(
        &self,
        at: &CallFacts<'_>,
        expr: phrost_hir::ExprId,
    ) -> Option<crate::resolve::Held> {
        let phrost_hir::body::ExprData::Closure {
            kind,
            return_type,
            body,
            ..
        } = at.hir.expr(expr)
        else {
            return self.invoked_value(at, expr);
        };
        if let Some(declared) = return_type {
            return Some(Held::Written(*declared));
        }
        if *kind != phrost_hir::body::ClosureKind::ArrowFunction {
            return self.inferred_closure_return(at, expr, *body);
        }
        let value = only_expression(at.hir, *body)?;
        let path = phrost_body::value_path_of(at.hir, value)?;
        // At the expression's own position, so a name written inside the arrow function resolves in
        // its scope rather than in the caller's.
        let inside = at.hir.expr(value).range().start();
        self.resolve_path(inside, at.hir, &path, at.budget.checked_sub(1)?)
    }

    /// What the call passed for one parameter, resolved to what it holds.
    pub(crate) fn argument_held(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        position: u16,
    ) -> Option<Held> {
        let written = at.written_argument(params, position)?;
        let path = phrost_body::value_path_of(at.hir, written)?;
        self.resolve_path(at.offset, at.hir, &path, at.budget.checked_sub(1)?)
    }

    /// The class a catalog names for a receiver that a previous call produced.
    ///
    /// `$storage = $manager->getStorage('node')` then `$storage->load($id)`. Nothing at the `load`
    /// call names the entity type and the receiver's class cannot either -- `SqlContentEntityStorage`
    /// is the storage for most of Drupal's content entity types at once -- so the only thing in the
    /// source that says `Node` is the id one link back.
    ///
    /// `declared` decides the shape and the catalog decides only the class. `load()` admits null and
    /// keeps admitting it, because an id that matches no row really does return null; that is the
    /// difference from [`Self::returned_from_argument`], where the declaration said `object` and had
    /// nothing worth keeping.
    ///
    /// Gated in the order the same lesson taught: there has to *be* a previous call with a literal,
    /// then the method has to be contracted, then the previous call has to be the right one, then the
    /// literal has to be a key -- and only then is the hierarchy climbed. `load` is a common name in
    /// a Drupal project and `getStorage` is not, so the third gate settles nearly all of them.
    pub(crate) fn returned_through(
        &self,
        hir: &FileHir,
        class_fqn: &str,
        method: &str,
        produced_by: Option<(&Name, &Name)>,
        declared: Option<&Held>,
    ) -> Option<Held> {
        let (through, key) = produced_by?;
        let contracts = self.skeleton.returns();

        let (named, yields) = contracts
            .forwarded_bindings(method)
            .iter()
            .filter(|binding| binding.through.eq_ignore_ascii_case(through.as_str()))
            .filter_map(|binding| {
                let class = contracts.catalog_class(&binding.catalog, key.as_str())?;
                let applies = class_fqn.eq_ignore_ascii_case(&binding.class)
                    || self.descends_from(class_fqn, &binding.class, HIERARCHY_DEPTH);
                applies.then_some((class, binding.yields))
            })
            .next()?;

        // Through the catalog rather than straight to a name, for the reason
        // `returned_from_argument` gives: a catalog may name a class the index does not have.
        let held = Held::Class(self.class_location(named)?.fqn);

        // An array of them says nothing about null and cannot: `loadMultiple()` returns an empty
        // array, never a null, so the declaration's nullability belongs to the array and not to what
        // it holds. Only the one-of-it case consults it.
        if yields == Forwarded::ManyOf {
            return Some(Held::ListOf(Box::new(held)));
        }

        match declared.map(|declared| self.null_reach_of(hir, declared)) {
            Some(SentinelReach::Possible | SentinelReach::Certain) => Some(Self::nullable(held)),
            _ => Some(held),
        }
    }
}
