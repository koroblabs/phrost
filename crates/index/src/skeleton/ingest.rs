//! Taking a file into the skeleton and taking it out again: ingest, install, the catalog claims a
//! file's declarations make, and the facts noted about names while it is read.

use super::*;

/// One catalog key a file's declarations carry, on its way into or out of the contract table.
///
/// A type rather than a tuple because the two kinds are claimed by different calls and only the
/// claiming direction cares which: see [`ProjectSkeleton::catalog_claims`], whose whole purpose is
/// that a caller need not know how many kinds there are.
pub(crate) struct CatalogClaim {
    catalog: Box<str>,
    key: Box<str>,
    value: ClaimValue,
}

/// What a claim says the key is, which is the one thing the two kinds do not share.
enum ClaimValue {
    /// The class that declares the key, for a catalog whose keys name one.
    Class(Box<str>),
    /// A line to show beside a key that names nothing -- the path a link template writes, or the
    /// function whose name carried the key. Answering a class here would make an argument bound to
    /// the catalog resolve to it; see `ReturnContracts::claim_derived_key`.
    Detail(Box<str>),
}

impl CatalogClaim {
    /// Records the claim, by whichever of the two calls its kind needs.
    pub(crate) fn into_table(self, returns: &mut ReturnContracts, file: FileId) {
        match self.value {
            ClaimValue::Class(class) => {
                returns.claim_key(file, &self.catalog, &self.key, &class);
            }
            ClaimValue::Detail(detail) => {
                returns.claim_derived_key(file, &self.catalog, &self.key, &detail);
            }
        }
    }
}

impl ProjectSkeleton {
    /// Parses, lowers, and ingests one file, replacing anything previously held for it.
    ///
    /// The unit of work is one file. Re-ingesting it touches only its own entries -- literally, by
    /// name -- so an edit costs what the file costs and not what the project costs.
    /// `path` must be absolute. It is what reading the file back needs -- a docblock is fetched on
    /// demand from a range in it -- and the short form a person reads is derived from the root
    /// instead. Passing a relative path here reads as working until something asks for text that was
    /// not retained, and then fails silently for every closed file.
    pub fn ingest(&mut self, file: FileId, path: &Path, origin: SourceOrigin, text: &str) {
        debug_assert!(
            path.is_absolute(),
            "ingest needs an absolute path, got {}",
            path.display()
        );
        // Bodies for project code only. A class declared inside a body -- `new class { ... }` above
        // all -- exists nowhere else, so a declaration-only lowering leaves the index with no facts
        // about it at all: `$this` inside its methods names a class the catalog has never heard of,
        // and every member reached through it is unresolvable. The bodies themselves are dropped
        // with the HIR at the end of this function; what survives is the declarations they held.
        //
        // Not for vendor or stubs, which is the whole memory rule: an anonymous class there can only
        // ever be named from inside its own file, and nobody puts a cursor in one.
        let lowered = if origin.wants_full_analysis() {
            phrost_lower::lower_text_with_bodies(
                &mut self.interner,
                file,
                text,
                &self.keyed_attributes,
            )
        } else {
            phrost_lower::lower_text(&mut self.interner, file, text, &self.keyed_attributes)
        };
        self.ingest_lowered(
            file,
            path,
            origin,
            text,
            FileStamp::of(text.as_bytes()),
            &lowered.hir,
        );
    }

    /// Ingests a file whose HIR the caller already lowered.
    ///
    /// Opening a buffer produces exactly the HIR this needs, and lowering the same text a second
    /// time to claim its declarations is the whole cost of opening a file twice over. The HIR may
    /// come from another interner: a `Name` compares by content, and the scope is rebuilt against
    /// this one, so nothing crosses that carries a key.
    ///
    /// Only sound for an origin that would have been body-lowered anyway -- see [`Self::ingest`].
    /// Handing a body-lowered vendor HIR to this would claim declarations the memory rule says the
    /// index never looks for.
    ///
    /// `stamp` is the caller's, because every caller already has it: a `SourceText` hashes its
    /// bytes when it is read. Hashing them again here was 104 ms of a 2.9 s cold start, and on the
    /// one thread that claims what the workers lowered -- nearly half of what that thread does.
    pub fn ingest_lowered(
        &mut self,
        file: FileId,
        path: &Path,
        origin: SourceOrigin,
        text: &str,
        stamp: FileStamp,
        hir: &phrost_hir::FileHir,
    ) {
        debug_assert!(
            path.is_absolute(),
            "ingest needs an absolute path, got {}",
            path.display()
        );
        let scope = FileScope::build(&mut self.interner, hir);
        // Read from the body, which exists here and nowhere else: a warm start never lowers, so
        // what a bound closure said has to travel through the codec like the rest of it.
        let bound_scopes: Vec<Name> = phrost_body::bound_scope_names(hir)
            .iter()
            .map(|short| self.interner.name(short))
            .collect();
        let classes = Self::collect_classes(&mut self.interner, &mut self.types, &scope, hir);
        let functions = Self::collect_functions(&mut self.interner, &mut self.types, &scope, hir);
        // Bodies, so only a file that was body-lowered contributes -- which is the project's own
        // code and nothing else. Derived here rather than in `install`, because this is the one
        // path that still has the HIR: a file read back from a cache has none, so what it declared
        // travels through the codec instead.
        let dispatches =
            Self::collect_dispatches(&self.returns, &mut self.interner, file, &scope, text, hir);
        // Same window and the same reason: the body is here and nowhere else, and what it said has
        // to travel through the codec because a warm start never lowers anything.
        let tables = Self::collect_declared_tables(&self.returns, &scope, text, hir);
        // The same window: a property's kept default and a method's body are here and nowhere else.
        let stated = Self::collect_stated(
            &self.returns,
            &mut self.interner,
            &mut self.types,
            &scope,
            text,
            hir,
        );
        let renders = Self::collect_renders(&self.returns, &scope, text, hir);
        let configured_this =
            Self::collect_configured_this(&self.returns, &mut self.interner, &scope, text, hir);
        let schema =
            Self::collect_schema(&self.returns, &mut self.interner, &scope, path, text, hir);
        let class_defaults = Self::collect_class_defaults(&scope, hir);
        let constructions = Self::collect_constructions(&self.returns, &scope, hir);
        let macros = Self::collect_macros(
            &self.returns,
            &mut self.interner,
            &mut self.types,
            &scope,
            text,
            hir,
        );
        let throws = Self::collect_throws(&mut self.interner, &scope, hir);
        let returned_paths = Self::collect_returned_paths(&mut self.interner, &scope, hir);
        let constants =
            crate::constant::ConstantRow::collect(&mut self.interner, &mut self.types, &scope, hir);

        // Remove first, unconditionally: a symbol the file no longer declares has to disappear,
        // and an update that only adds would leave the old name resolving to a stale location.
        // Claiming is `install`'s, so that the two paths a file can enter the table by cannot
        // disagree about what a file entering it means.
        self.retract(file);

        self.install(
            file,
            FileSkeleton {
                origin,
                stamp,
                // Set by the caller that read the file, if one did: this path is also how an
                // editor's buffer enters the index, and a buffer has no metadata worth trusting.
                fingerprint: None,
                // Retained only to break FQN conflicts deterministically -- see `rank`.
                path: Arc::from(path),
                scope,
                classes,
                functions,
                // The project's own code only, which is the same set a sweep reads.
                words: matches!(origin, SourceOrigin::User)
                    .then(|| crate::words::WordSet::of(text)),
                bound_scopes: bound_scopes.into_boxed_slice(),
                strict_types: hir.strict_types(),
                // Docblocks, which the HIR has and a cache-read file does not -- so this is derived
                // on the one path that can and travels through the codec on the other, exactly as
                // `dispatches` below does.
                throws,
                returned_paths,
                constants,
            },
            Said {
                dispatches,
                tables,
                stated,
                renders,
                configured_this,
                schema,
                class_defaults,
                constructions,
                macros,
            },
        );
    }

    /// The one place a file enters the table, whether it was just lowered or just read off a cache.
    ///
    /// One place because everything derived from a file's rows has to be derived on both paths, and
    /// two call sites is how one of them comes to be forgotten -- the shape §8 records for the
    /// lowering gate and for the catalog's keys. `claim` was already duplicated across the two.
    pub(crate) fn install(&mut self, file: FileId, mut entry: FileSkeleton, said: Said) {
        let Said {
            dispatches,
            tables,
            stated,
            renders,
            configured_this,
            schema,
            class_defaults,
            constructions,
            macros,
        } = said;
        // A dependency's imports have done their work by now -- everything the file declares was
        // resolved against them on the way here -- and nothing reads a closed file's imports again.
        // Kept for the project's own files, which are the ones that get opened and edited.
        if !entry.origin.wants_full_analysis() {
            entry.scope.forget_imports();
        }
        let declared: Vec<Name> = entry
            .classes
            .iter()
            .map(|class| class.fqn.clone())
            .collect();
        self.forget_flattened_from(&declared);
        for name in entry.bound_scopes.iter() {
            self.note_bound_scope(&name.clone());
        }
        for used in entry.classes.iter().flat_map(|class| class.uses.iter()) {
            let files = self
                .trait_users
                .entry(Self::trait_key(used.fqn.as_str()))
                .or_default();
            if let Err(at) = files.binary_search(&file) {
                files.insert(at, file);
            }
        }
        for class in &entry.classes {
            if class.is_attribute() {
                let short = phrost_model::short_name(class.fqn.as_str()).to_owned();
                let key = self.interner.key(&short);
                if let Err(at) = self.attributes.binary_search(&key) {
                    self.attributes.insert(at, key);
                }
            }
            // Whether a `set` hook this class declares could be an override of somebody else's
            // property -- see [`Self::set_hooked`].
            let could_override =
                !class.extends.is_empty() || class.kind == phrost_sema::ClassKind::Trait;
            for member in &class.members {
                if member.kind == MemberKind::Method
                    && (self.returns_never(member.ty, member.doc_ty)
                        || self.contract_returns_never(member.contract.as_deref()))
                {
                    self.note_never_returning(&member.name);
                }
                if member.kind == MemberKind::Method
                    && matches!(
                        member.contract.as_deref(),
                        Some(phrost_sema::Contract::ReceiverOut { .. })
                    )
                {
                    self.note_receiver_out(&member.name);
                }
                // A property too: a `get` hook's tags are stored on the property it reads.
                if matches!(
                    member.contract.as_deref(),
                    Some(phrost_sema::Contract::Members(_))
                ) {
                    self.note_asserting_members(&member.name);
                }
                if self.asserts_a_condition(member.contract.as_deref()) {
                    self.note_asserting_condition(&member.name);
                }
                if member.modifiers.hooks == phrost_sema::Hooks::Settable && could_override {
                    self.note_set_hooked(&member.name);
                }
            }
        }
        for function in &entry.functions {
            // The short name, because that is what a call writes. A free function's row carries an
            // index into the file's declared symbols rather than a name of its own.
            let never = self.returns_never(function.ty(), function.doc_ty())
                || self.contract_returns_never(function.contract());
            let asserts = Self::asserts_about_an_argument(function.contract());
            let condition = self.asserts_a_condition(function.contract());
            if (never || asserts || condition)
                && let Some(symbol) = entry.scope.symbols().get(function.symbol() as usize)
            {
                let short = phrost_model::short_name(symbol.fqn.as_str()).to_owned();
                let name = self.interner.name(&short);
                if never {
                    self.note_never_returning(&name);
                }
                if asserts {
                    self.note_asserting_arguments(&name);
                }
                if condition {
                    self.note_asserting_condition(&name);
                }
            }
        }

        for row in &dispatches {
            self.returns
                .claim_dispatch(&row.catalog, row.call.name.as_str(), row.call.clone());
        }
        if !dispatches.is_empty() {
            self.dispatches.insert(file, dispatches);
        }
        if !tables.is_empty() {
            for table in &tables {
                self.returns.add_property_table(
                    &table.catalog,
                    &table.kind,
                    table.properties.clone(),
                    table.complete,
                );
            }
            self.declared_tables.insert(file, tables);
            // Every table again, because interning is what a shape is: one file adding one is a
            // few hundred rows re-walked, and on a real checkout it happens once per declaring
            // file -- seventy-three times against thirty thousand ingests. Folded in here rather
            // than left to a caller, because a second place to remember is a place to forget.
            self.intern_property_shapes();
        }

        if !stated.is_empty() {
            self.stated.insert(file, stated);
        }
        if !renders.is_empty() {
            self.renders.insert(file, renders);
        }
        if !configured_this.is_empty() {
            self.configured_this.insert(file, configured_this);
        }
        if !schema.is_empty() {
            self.schemas.insert(file, schema);
            self.schema = std::sync::OnceLock::new();
        }
        if !constructions.is_empty() {
            self.constructions.insert(file, constructions);
        }
        if !class_defaults.is_empty() {
            self.class_defaults.insert(file, class_defaults);
        }
        if !macros.is_empty() {
            self.macros.insert(file, macros);
        }

        self.claim(file, entry.scope());
        self.files.insert(file, entry);
    }

    /// Whether either of a declaration's two return types is `never`.
    ///
    /// Both, because the docblock's is ranked against the signature's rather than merged with it,
    /// and `@return never` on an unannotated method is how this is written before PHP 8.1.
    fn returns_never(
        &self,
        ty: Option<phrost_ty::TypeId>,
        doc_ty: Option<phrost_ty::TypeId>,
    ) -> bool {
        [ty, doc_ty].into_iter().flatten().any(|id| {
            matches!(
                self.types.get(id),
                phrost_ty::TypeRef::Builtin(phrost_model::BuiltinTy::Never)
            )
        })
    }

    /// Whether a branch of a declaration's contract is `never`.
    ///
    /// WordPress's `wp_die()` is `($args is array{exit: false} ? void : never)`: whether it returns is
    /// decided at the call, so the declaration says neither, and only the contract can put the name
    /// on the list. It passed on WordPress by coincidence -- a customizer method of the same name
    /// declares `@return never` -- and nowhere else.
    fn contract_returns_never(&self, contract: Option<&phrost_sema::Contract>) -> bool {
        let never = |branch: &phrost_sema::ReturnBranch| match branch {
            phrost_sema::ReturnBranch::Ty(id) => self.returns_never(Some(*id), None),
            _ => false,
        };
        match contract {
            Some(phrost_sema::Contract::ConditionalReturn {
                then, otherwise, ..
            }) => never(then) || never(otherwise),
            Some(phrost_sema::Contract::TestChain { cases, otherwise }) => {
                never(otherwise) || cases.iter().any(|case| never(&case.then))
            }
            Some(phrost_sema::Contract::LiteralCases {
                cases, otherwise, ..
            }) => never(otherwise) || cases.iter().any(|(_, branch)| never(branch)),
            _ => false,
        }
    }

    /// Whether a declaration's contract asserts something about one of its arguments, per branch.
    ///
    /// Only the suffixed forms. An unsuffixed `@phpstan-assert` holds unconditionally and is applied
    /// where the call is written, by the call-statement walk -- it never needs a guard to be read
    /// through, so putting its name here would gate nothing and cost a lookup.
    fn asserts_about_an_argument(contract: Option<&phrost_sema::Contract>) -> bool {
        matches!(
            contract,
            Some(phrost_sema::Contract::Argument {
                when_true: Some(_),
                ..
            })
        )
    }

    fn note_asserting_arguments(&mut self, name: &Name) {
        if !self
            .asserting_arguments
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name.as_str()))
        {
            self.asserting_arguments.push(name.clone());
        }
    }

    /// Whether anything in the project declares a *function* of this name whose contract asserts
    /// about an argument. See [`Self::asserting_arguments`].
    ///
    /// Functions only. A method's argument assertion is reached through a root that names the
    /// method and the class it was found on, which the guard reader builds from the receiver it
    /// already has -- there is no name to guess and so nothing to gate.
    pub fn declares_argument_assertion(&self, name: &str) -> bool {
        self.asserting_arguments
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name))
    }

    fn note_bound_scope(&mut self, name: &Name) {
        if !self
            .bound_scopes
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name.as_str()))
        {
            self.bound_scopes.push(name.clone());
        }
    }

    /// Whether any file but `file` could hold `name`, asked of the word sets.
    ///
    /// The cheap half of "does anything use this". A word set is exact about *absence*: a file
    /// whose set does not hold the word cannot mention it, in code or in a comment or in a
    /// string. So a name no other file's set holds is used by nobody, and one that some set does
    /// hold has only failed to be ruled out -- which is the direction a report about absence has
    /// to be wrong in.
    ///
    /// A scan of the project's own files with a binary search each, which is what makes this
    /// affordable inside a diagnostics budget where a reference sweep is not: 1 674 files at the
    /// median 88 words is a few hundred microseconds, against 2.8 ms for the sweep that would
    /// otherwise answer it.
    pub fn mentioned_outside(&self, file: FileId, name: &str) -> bool {
        self.mentioned_outside_among(file, &[name])[0]
    }

    /// [`Self::mentioned_outside`] for many names at once, in one pass over the file table.
    ///
    /// The table holds every file the project reaches -- 28 886 on the reference checkout, of
    /// which 1 753 carry a word set -- so asking one name at a time walked all of them per name.
    /// A file declaring two hundred methods paid that two hundred times, and it was nine of the
    /// sixteen milliseconds its diagnostics cost.
    ///
    /// Each name is hashed once rather than once per file, which on the same file was the other
    /// half of the cost: three hundred thousand hashes of the same two hundred strings.
    pub fn mentioned_outside_among(&self, file: FileId, names: &[&str]) -> Vec<bool> {
        let needles: Vec<Box<[u64]>> = names
            .iter()
            .map(|name| crate::words::WordSet::needle(name))
            .collect();
        let mut found = vec![false; names.len()];
        let mut left = names.len();
        for (&id, entry) in &self.files {
            // A file with no word set is a dependency or a stub, which is not searched: the set
            // is kept for the project's own code because that is the only code a sweep reads and
            // the only code anybody renames. Treating a missing set as "may hold" instead would
            // make every answer yes, since a real checkout is 27 000 files of dependency.
            let Some(words) = entry.words.as_ref().filter(|_| id != file) else {
                continue;
            };
            for (seen, needle) in found.iter_mut().zip(&needles) {
                if !*seen && words.may_hold_words(needle) {
                    *seen = true;
                    left -= 1;
                }
            }
            if left == 0 {
                break;
            }
        }
        found
    }

    /// Whether anything in the project gives a closure this class's scope.
    ///
    /// The filter in front of a claim that a private member is reachable from its own file only.
    /// By short name, and accumulating rather than withdrawn with the file that wrote it: both
    /// make it suppress more than it must, which is the direction a check about *absence* has to
    /// be wrong in.
    pub fn is_bound_scope(&self, short_name: &str) -> bool {
        self.bound_scopes
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(short_name))
    }

    /// Whether a declaration asserts, unconditionally, that a parameter is `true` or `false`.
    fn asserts_a_condition(&self, contract: Option<&phrost_sema::Contract>) -> bool {
        matches!(
            contract,
            Some(phrost_sema::Contract::Argument {
                ty,
                negated: false,
                when_true: None,
                ..
            }) if matches!(
                self.types.get(*ty),
                phrost_ty::TypeRef::Builtin(
                    phrost_model::BuiltinTy::True | phrost_model::BuiltinTy::False
                )
            )
        )
    }

    fn note_asserting_condition(&mut self, name: &Name) {
        let lower = name.as_str().to_ascii_lowercase();
        if let Err(at) = self
            .asserting_conditions
            .binary_search_by(|known| (**known).cmp(lower.as_str()))
        {
            self.asserting_conditions.insert(at, lower.into_boxed_str());
        }
    }

    /// Whether anything in the project declares a function or method of this name asserting that
    /// a parameter is `true` or `false`. See [`Self::asserting_conditions`].
    pub fn declares_condition_assertion(&self, name: &str) -> bool {
        let lowered = name.bytes().map(|byte| byte.to_ascii_lowercase());
        self.asserting_conditions
            .binary_search_by(|known| known.bytes().cmp(lowered.clone()))
            .is_ok()
    }

    fn note_asserting_members(&mut self, name: &Name) {
        let lower = name.as_str().to_ascii_lowercase();
        if let Err(at) = self
            .asserting_members
            .binary_search_by(|known| (**known).cmp(lower.as_str()))
        {
            self.asserting_members.insert(at, lower.into_boxed_str());
        }
    }

    /// Whether anything in the project declares a method of this name whose `@assert` tags speak
    /// for a member of its receiver. See [`Self::asserting_members`].
    pub fn declares_member_assertion(&self, name: &str) -> bool {
        let lowered = name.bytes().map(|byte| byte.to_ascii_lowercase());
        self.asserting_members
            .binary_search_by(|known| known.bytes().cmp(lowered.clone()))
            .is_ok()
    }

    fn note_receiver_out(&mut self, name: &Name) {
        if !self
            .receiver_out
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name.as_str()))
        {
            self.receiver_out.push(name.clone());
        }
    }

    /// Whether anything in the project declares a method of this name that says what its receiver
    /// holds once it returns. See [`Self::receiver_out`].
    pub fn declares_receiver_out(&self, name: &str) -> bool {
        self.receiver_out
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name))
    }

    fn note_never_returning(&mut self, name: &Name) {
        if !self
            .never_returning
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name.as_str()))
        {
            self.never_returning.push(name.clone());
        }
    }

    fn note_set_hooked(&mut self, name: &Name) {
        if !self
            .set_hooked
            .iter()
            .any(|known| known.as_str() == name.as_str())
        {
            self.set_hooked.push(name.clone());
        }
    }

    /// Whether any class in the project declares a property of this name with a `set` hook.
    ///
    /// The filter in front of reporting a write to a read-only property. Exactly, because PHP
    /// compares property names exactly -- `$name` and `$Name` are two properties.
    pub fn is_set_hooked(&self, name: &str) -> bool {
        self.set_hooked.iter().any(|known| known.as_str() == name)
    }

    /// The folded short name of every class the project declares `#[Attribute]` on.
    ///
    /// Sorted, deduplicated, and a superset: what is offered from it is still checked against the
    /// class's own skeleton. See [`Self::attributes`].
    pub fn attribute_names(&self) -> &[NameKey] {
        &self.attributes
    }

    /// Whether anything in the project declares a callable of this name that returns `never`.
    ///
    /// The filter in front of a full resolution. `false` is the answer for nearly every call in a
    /// project and costs a scan of a handful of short strings.
    pub fn declares_never_returning(&self, name: &str) -> bool {
        self.never_returning
            .iter()
            .any(|known| known.as_str().eq_ignore_ascii_case(name))
    }

    /// Forgets a file entirely, as when it is deleted on disk.
    pub fn remove(&mut self, file: FileId) {
        self.retract(file);
        self.files.remove(&file);
    }

    /// The catalog keys a file's declarations claim, as `(catalog, key, class)`.
    ///
    /// One function, used by both [`Self::claim`] and [`Self::retract`], so that what is withdrawn
    /// is exactly what was recorded. Two derivations of this is how a re-ingested file comes to
    /// leave a key behind pointing at a class it no longer declares.
    ///
    /// A catalog key is not a name PHP has -- it is an entity type id, a plugin id, a service id --
    /// so it is not in the symbol catalog. What makes it findable is that the class carrying the
    /// attribute *is* the answer.
    fn declared_keys(&self, scope: &FileScope) -> Vec<(Box<str>, Box<str>, Box<str>)> {
        if !self.returns.names_any_attribute_key() {
            return Vec::new();
        }

        scope
            .attribute_literals()
            .iter()
            // An entry of an array argument is never the key itself: it is half of a derived one,
            // which `Self::derived_keys` spells from two literals at once.
            .filter(|literal| literal.key.is_none())
            .filter_map(|literal| {
                let catalog = self
                    .returns
                    .catalog_of_attribute(literal.attribute.as_str(), &literal.argument)?;
                let symbol = scope.symbols().get(literal.symbol as usize)?;
                Some((
                    catalog.into(),
                    literal.value.clone(),
                    symbol.fqn.as_str().into(),
                ))
            })
            .collect()
    }

    /// The catalog keys a file's declarations *spell*, as `(catalog, key, detail)`.
    ///
    /// Apart from [`Self::declared_keys`] because these name nothing: `entity.node.canonical` is a
    /// route generated from the `canonical` link template of the `node` entity type, and the class
    /// carrying that template is not what the route resolves to. What travels instead is the entry's
    /// own value -- the path -- which is the line a route read from YAML already shows.
    ///
    /// Grouped by declaration, because a derived key needs two literals of the same occurrence: the
    /// argument that names it and the entry that keys it. One class declares one such attribute, so
    /// the declaration is the occurrence.
    ///
    /// Used by both `claim` and `retract`, for the reason [`Self::declared_keys`] gives.
    fn derived_keys(&self, scope: &FileScope) -> Vec<(Box<str>, Box<str>, Box<str>)> {
        if !self.returns.derives_any_key() {
            return Vec::new();
        }

        let mut found = Vec::new();
        let literals = scope.attribute_literals();
        let mut at = 0;
        while at < literals.len() {
            let symbol = literals[at].symbol;
            let attribute = literals[at].attribute.clone();
            let end = literals[at..]
                .iter()
                .position(|literal| {
                    literal.symbol != symbol || literal.attribute.as_str() != attribute.as_str()
                })
                .map_or(literals.len(), |offset| at + offset);
            let written = literals[at..end]
                .iter()
                .map(|literal| {
                    (
                        literal.argument.clone(),
                        &*literal.value,
                        literal.key.as_deref(),
                    )
                })
                .collect::<Vec<_>>();
            for (catalog, key, detail) in self.returns.derived_keys_of(attribute.as_str(), &written)
            {
                found.push((catalog.into(), key, detail.into()));
            }
            at = end;
        }
        found
    }

    /// The catalog keys a file's *declaration names* carry, as `(catalog, key, detail)`.
    ///
    /// A hook implementation is a plain function whose name is the contract:
    /// `app_core_notifications_alter()` implements `notifications_alter` because it is named
    /// `<extension>_<hook>`, and nothing else in the checkout says the hook exists. So the name is
    /// the only place to read it from.
    ///
    /// Functions only. A class named `<extension>_<something>` is not a convention any framework
    /// here has, and walking every class's name would put the whole vendor tree through the split.
    ///
    /// Used by both `claim` and `retract`, for the reason [`Self::declared_keys`] gives.
    fn derived_names(&self, scope: &FileScope) -> Vec<(Box<str>, Box<str>, Box<str>)> {
        if !self.returns.derives_any_name() {
            return Vec::new();
        }

        scope
            .symbols()
            .iter()
            .filter(|symbol| symbol.kind == SymbolKind::Function)
            .filter_map(|symbol| {
                let name = short_name(symbol.fqn.as_str());
                let (catalog, key) = self.returns.name_key_of(name)?;
                Some((catalog.into(), key, symbol.fqn.as_str().into()))
            })
            .collect()
    }

    /// Every catalog key one file's declarations carry, in all three of the ways they can.
    ///
    /// One reader rather than three loops at each caller, because there are three callers -- ingest
    /// through [`Self::claim`], its mirror in [`Self::retract`], and [`Self::adopt`] taking on a
    /// stored index -- and the three kinds arrived separately. `adopt` re-claimed the *declared*
    /// keys alone, so a warm start held every key an attribute named and none that a declaration
    /// spelled or that a function's own name carried: 1 038 hook names and 277 generated routes
    /// present on a cold start and gone on every start after it, with nothing failing anywhere.
    ///
    /// So a fourth kind must not be addable to one caller and not the others. Added here, it
    /// reaches all three, and the callers below have nothing to say about which kinds exist.
    ///
    /// Returned as a list rather than claimed in place because two of the callers hold a borrow of
    /// the file table while they work; see [`Self::retract`].
    pub(crate) fn catalog_claims(&self, scope: &FileScope) -> Vec<CatalogClaim> {
        let declared = self
            .declared_keys(scope)
            .into_iter()
            .map(|(catalog, key, class)| CatalogClaim {
                catalog,
                key,
                value: ClaimValue::Class(class),
            });
        let spelled = self
            .derived_keys(scope)
            .into_iter()
            .chain(self.derived_names(scope))
            .map(|(catalog, key, detail)| CatalogClaim {
                catalog,
                key,
                value: ClaimValue::Detail(detail),
            });
        declared.chain(spelled).collect()
    }

    /// Records every name a file declares in the catalog.
    ///
    /// One place, because a restored file has to claim exactly what a freshly ingested one does. Two
    /// copies of this loop is how a cached index comes to resolve a name the built one does not.
    fn claim(&mut self, file: FileId, scope: &FileScope) {
        for claim in self.catalog_claims(scope) {
            claim.into_table(&mut self.returns, file);
        }

        for (index, symbol) in scope.symbols().iter().enumerate() {
            let Some(key) = CatalogKey::for_symbol(&mut self.interner, symbol.kind, &symbol.fqn)
            else {
                continue;
            };
            // Only a name somebody could type goes into the short-name index; see
            // `OwnerCatalog::insert`. Derived from the symbol here and from the same field in
            // `retract`, so a withdrawal cannot disagree with what the claim recorded.
            let short = symbol
                .is_nameable()
                .then(|| self.interner.key(short_name(symbol.fqn.as_str())));
            let namespaces = match symbol.is_nameable() {
                true => OwnerCatalog::namespaces_of(&mut self.interner, &symbol.fqn),
                false => Vec::new(),
            };
            self.owners.insert(
                key,
                short,
                Declarer {
                    file,
                    symbol: u32::try_from(index).expect("symbol count fits in u32"),
                    kind: symbol.kind,
                },
                namespaces,
            );
        }
    }

    /// Withdraws every catalog claim a file previously made.
    ///
    /// Derived from the symbols still held for that file rather than from a reverse index: it is the
    /// same information, exactly, and one copy of a fact cannot disagree with itself.
    fn retract(&mut self, file: FileId) {
        let Some(previous) = self.files.get(&file) else {
            return;
        };
        let declared: Vec<Name> = previous
            .classes
            .iter()
            .map(|class| class.fqn.clone())
            .collect();
        let used: Vec<u64> = previous
            .classes
            .iter()
            .flat_map(|class| class.uses.iter())
            .map(|used| Self::trait_key(used.fqn.as_str()))
            .collect();
        self.forget_flattened_from(&declared);
        for key in used {
            if let Some(files) = self.trait_users.get_mut(&key) {
                if let Ok(at) = files.binary_search(&file) {
                    files.remove(at);
                }
                if files.is_empty() {
                    self.trait_users.remove(&key);
                }
            }
        }
        // Collected before the withdrawal because deriving them borrows the file table that the
        // withdrawal needs mutably -- which is also why the reader hands back a list.
        let claimed = self.catalog_claims(&previous.scope);
        for claim in claimed {
            self.returns.withdraw_key(file, &claim.catalog, &claim.key);
        }
        // What the file was seen to reach goes with it, keyed like the claims above: a file that
        // no longer exists cannot be the reason a member is alive.
        self.lock_reached().forget(file);

        // Withdrawn from the rows still held for the file, so what leaves is exactly what was
        // recorded -- the same rule the declared keys above follow, and the reason neither is
        // derived twice.
        for row in self.dispatches.remove(&file).unwrap_or_default() {
            self.returns
                .withdraw_dispatch(file, &row.catalog, row.call.name.as_str());
        }

        // A kind is declared by exactly one class, so the file that declared it is the file that
        // takes it away. Withdrawn from what was recorded rather than by scanning the tables,
        // which is §8's rule about a file's claims being keyed and never scanned.
        self.stated.remove(&file);
        self.renders.remove(&file);
        self.configured_this.remove(&file);
        if self.schemas.remove(&file).is_some() {
            self.schema = std::sync::OnceLock::new();
        }
        self.class_defaults.remove(&file);
        self.constructions.remove(&file);
        self.macros.remove(&file);
        for table in self.declared_tables.remove(&file).unwrap_or_default() {
            self.returns
                .withdraw_property_table(&table.catalog, &table.kind);
        }

        let Some(previous) = self.files.get(&file) else {
            return;
        };
        // Collected first because computing a catalog key interns, and interning needs the mutable
        // borrow this one is holding. The names are `Arc`s, so the clone is a refcount bump.
        let declared = previous
            .scope
            .symbols()
            .iter()
            .map(|symbol| (symbol.kind, symbol.fqn.clone(), symbol.is_nameable()))
            .collect::<Vec<_>>();

        // Enumerated over the same list `claim` enumerated, so each index is the one its claim
        // recorded.
        for (index, (kind, fqn, is_nameable)) in declared.into_iter().enumerate() {
            let Some(key) = CatalogKey::for_symbol(&mut self.interner, kind, &fqn) else {
                continue;
            };
            let short = is_nameable.then(|| self.interner.key(short_name(fqn.as_str())));
            let namespaces = match is_nameable {
                true => OwnerCatalog::namespaces_of(&mut self.interner, &fqn),
                false => Vec::new(),
            };
            let index = u32::try_from(index).expect("symbol count fits in u32");
            self.owners
                .remove_claim(&key, short.as_ref(), (file, index), &namespaces);
        }
    }
}
