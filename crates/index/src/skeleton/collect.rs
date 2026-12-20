//! Reading a lowered file into the rows the skeleton keeps: its classes, functions, returned paths
//! and what each can throw.

use super::*;

/// The class a `@mixin` tag names, whether or not it was given arguments.
fn mixin_name(hir: &FileHir, id: phrost_hir::TypeRefId) -> Option<phrost_hir::NameRefId> {
    match hir.type_ref(id) {
        phrost_hir::TypeRefData::Named(name) => Some(*name),
        phrost_hir::TypeRefData::Generic { base, .. } => mixin_name(hir, *base),
        _ => None,
    }
}

/// A member's declaration words, carried across the boundary one word at a time.
///
/// Named rather than by handing the packed byte over: the two structs are one vocabulary written
/// twice, and passing the bits would make their bit *order* load-bearing and silent -- the shape §8
/// calls two constructors of one rule.
fn member_modifiers(data: phrost_hir::MemberModifiers) -> MemberModifiers {
    let mut out = MemberModifiers::default();
    out.set_static(data.is_static());
    out.set_abstract(data.is_abstract());
    out.set_final(data.is_final());
    out.set_readonly(data.is_readonly());
    out.set_no_discard(data.is_no_discard());
    out.set_override(data.is_override());
    out.set_deprecated(data.is_deprecated());
    out.set_marked(data.is_marked());
    out.hooks = match data.hooks {
        phrost_hir::Hooks::None => phrost_sema::Hooks::None,
        phrost_hir::Hooks::Settable => phrost_sema::Hooks::Settable,
        phrost_hir::Hooks::BackedGet => phrost_sema::Hooks::BackedGet,
        phrost_hir::Hooks::DeclaredGet => phrost_sema::Hooks::DeclaredGet,
        phrost_hir::Hooks::VirtualGet => phrost_sema::Hooks::VirtualGet,
    };
    out
}

impl ProjectSkeleton {
    /// The member chain one declaration hands back, for a caller that resolved a call to it.
    ///
    /// Keyed the way [`Self::declared_throws`] is and for the same reason: resolving a call already
    /// answers with the file and the declaring class.
    pub fn declared_return_path(
        &self,
        file: FileId,
        owner: Option<&str>,
        name: &str,
    ) -> Option<&crate::ReturnedRow> {
        self.files.get(&file)?.returned_paths.iter().find(|row| {
            row.name.as_str().eq_ignore_ascii_case(name)
                && match (&row.owner, owner) {
                    (Some(declared), Some(asked)) => declared.as_str() == asked,
                    (None, None) => true,
                    _ => false,
                }
        })
    }

    /// What one declaration's `@throws` tags named, for a caller that resolved a call to it.
    ///
    /// Keyed by file because that is what resolving a call already answers: a `SymbolLocation`
    /// carries the file and the declaring class, so nothing project-wide has to be kept. A linear
    /// scan of the file's rows, which is right rather than lazy -- the table holds only the
    /// declarations that wrote a tag, so a file has a handful and most have none at all.
    pub fn declared_throws(&self, file: FileId, owner: Option<&str>, name: &str) -> &[Name] {
        let Some(entry) = self.files.get(&file) else {
            return &[];
        };
        entry
            .throws
            .iter()
            .find(|row| {
                row.name.as_str().eq_ignore_ascii_case(name)
                    && match (&row.owner, owner) {
                        // A method's owner is compared exactly: two classes of one project differ
                        // only by namespace often enough that a short-name match would answer
                        // about the wrong one.
                        (Some(declared), Some(asked)) => declared.as_str() == asked,
                        (None, None) => true,
                        _ => false,
                    }
            })
            .map_or(&[][..], |row| &row.classes)
    }

    /// The member chain every declaration in the file hands back, for the ones that name no type.
    ///
    /// Its own pass beside [`Self::collect_throws`], and resolved the same way: the root's class
    /// name against the declaring file's own imports, which nothing else in the project can change.
    /// The *steps* stay names -- what class each walks into is the caller's question, and answering
    /// it here would need every file indexed before this one.
    pub(crate) fn collect_returned_paths(
        interner: &mut Interner,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Box<[crate::ReturnedRow]> {
        let mut found = Vec::new();

        let resolve_root = |interner: &mut Interner,
                            namespace: &phrost_defmap::NamespaceScope,
                            path: &phrost_hir::ReturnedPathData| {
            match &path.root {
                // `$this`, `static::` and `self::` all mean the class the *caller* reached this
                // declaration through, which is a better answer than the one that declared it.
                phrost_hir::ReturnRootData::Receiver => None,
                phrost_hir::ReturnRootData::Named(name_ref) => {
                    let name_ref = hir.name_ref(*name_ref);
                    let resolution = namespace.resolve(
                        name_ref.path.as_str(),
                        name_ref.anchor,
                        ImportKind::ClassLike,
                    );
                    Some(interner.name(resolution.primary().fqn()))
                }
            }
        };

        // A `Foo::class` is a name as written, so it resolves where the root does and for the same
        // reason: the file that wrote it is the only place its imports are known.
        let resolve_key = |interner: &mut Interner,
                           namespace: &phrost_defmap::NamespaceScope,
                           path: &phrost_hir::ReturnedPathData| {
            path.key.as_ref().map(|key| match key {
                phrost_hir::ReturnedKeyData::Text(text) => crate::ReturnedKey::Text(text.clone()),
                phrost_hir::ReturnedKeyData::Class { path, anchor } => {
                    let resolution =
                        namespace.resolve(path.as_str(), *anchor, ImportKind::ClassLike);
                    crate::ReturnedKey::Class(interner.name(resolution.primary().fqn()))
                }
            })
        };

        for (id, class) in hir.classes() {
            let namespace = scope.scope_of(class.namespace);
            let owner = scope
                .symbol_of(DeclarationSource::Class(id))
                .map_or_else(|| class.name.clone(), |symbol| symbol.fqn.clone());
            for &member in hir.member_list(class.members) {
                let data = hir.member(member);
                let Some(path) = data.returned_path.as_ref() else {
                    continue;
                };
                let root = resolve_root(interner, namespace, path);
                let key = resolve_key(interner, namespace, path);
                found.push(crate::ReturnedRow {
                    owner: Some(owner.clone()),
                    name: data.name.clone(),
                    root,
                    steps: path.steps.clone(),
                    key,
                });
            }
        }

        for (id, function) in hir.functions() {
            let Some(path) = function.returned_path.as_ref() else {
                continue;
            };
            let namespace = scope.scope_of(function.namespace);
            let root = resolve_root(interner, namespace, path);
            let key = resolve_key(interner, namespace, path);
            found.push(crate::ReturnedRow {
                owner: None,
                // Fully qualified, because that is what resolving a call to a free function answers
                // with -- the rule `collect_throws` states beside its own.
                name: scope
                    .symbol_of(DeclarationSource::Function(id))
                    .map_or_else(|| function.name.clone(), |symbol| symbol.fqn.clone()),
                root,
                steps: path.steps.clone(),
                key,
            });
        }

        found.into_boxed_slice()
    }

    /// What every declaration in the file documented itself as throwing.
    ///
    /// Its own pass rather than a field filled inside [`Self::collect_classes`], because the
    /// answer is a *name* and that function's business is types: a `@throws` class goes into no
    /// type table, and threading a second output through a function that builds rows would tie the
    /// sparse table's shape to the dense one's. Resolved here for the reason everything else is --
    /// against the declaring file's own namespace and imports, which nothing else in the project
    /// can change.
    ///
    /// Only declarations that wrote a tag appear, which is what keeps the table worth having.
    pub(crate) fn collect_throws(
        interner: &mut Interner,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Box<[crate::ThrownRow]> {
        let mut found = Vec::new();

        let resolve = |interner: &mut Interner,
                       namespace: &phrost_defmap::NamespaceScope,
                       list: lspkit_arena::IdSlice<phrost_hir::TypeRefId>| {
            let classes: Box<[Name]> = hir
                .type_ref_list(list)
                .iter()
                .filter_map(|&id| match hir.type_ref(id) {
                    // A tag naming anything else -- `@throws mixed`, or a union operand that is not
                    // a class -- says nothing about what is thrown and is left out rather than
                    // recorded as a name nothing declares.
                    phrost_hir::TypeRefData::Named(name_ref) => {
                        let name_ref = hir.name_ref(*name_ref);
                        let resolution = namespace.resolve(
                            name_ref.path.as_str(),
                            name_ref.anchor,
                            ImportKind::ClassLike,
                        );
                        Some(interner.name(resolution.primary().fqn()))
                    }
                    _ => None,
                })
                .collect();
            classes
        };

        for (id, class) in hir.classes() {
            let namespace = scope.scope_of(class.namespace);
            let owner = scope
                .symbol_of(DeclarationSource::Class(id))
                .map_or_else(|| class.name.clone(), |symbol| symbol.fqn.clone());
            for &member in hir.member_list(class.members) {
                let data = hir.member(member);
                if data.throws.is_empty() {
                    continue;
                }
                let classes = resolve(interner, namespace, data.throws);
                if classes.is_empty() {
                    continue;
                }
                found.push(crate::ThrownRow {
                    owner: Some(owner.clone()),
                    name: data.name.clone(),
                    classes,
                });
            }
        }

        for (id, function) in hir.functions() {
            if function.throws.is_empty() {
                continue;
            }
            let namespace = scope.scope_of(function.namespace);
            let classes = resolve(interner, namespace, function.throws);
            if classes.is_empty() {
                continue;
            }
            found.push(crate::ThrownRow {
                owner: None,
                // Fully qualified, because that is what resolving a call to a free function
                // answers with -- where a *method* is answered by its own short name and the class
                // that declares it. Keying this by `function.name` instead looked right and made
                // every namespaced function's tag unfindable.
                name: scope
                    .symbol_of(DeclarationSource::Function(id))
                    .map_or_else(|| function.name.clone(), |symbol| symbol.fqn.clone()),
                classes,
            });
        }

        found.into_boxed_slice()
    }

    /// Builds one entry per declared function: its parameters and its return type.
    ///
    /// Driven off the declared symbols rather than off the HIR's function list, because the symbol
    /// index is the identity the catalog stores — deriving it afterwards would mean matching on
    /// something else and hoping the two agree.
    pub(crate) fn collect_functions(
        interner: &mut Interner,
        types: &mut TypeTable,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Vec<FunctionRow> {
        scope
            .symbols()
            .iter()
            .enumerate()
            .filter_map(|(index, symbol)| match symbol.source {
                DeclarationSource::Function(id) => Some((index, id)),
                _ => None,
            })
            .map(|(index, id)| {
                let data = hir.function(id);
                let mut lower = TypeLowerer {
                    hir,
                    namespace: scope.scope_of(data.namespace),
                    interner,
                    types,
                };
                let ty = lower.lower_optional(data.return_type);
                let doc_ty = lower.lower_optional(data.doc_return_type);
                let params = hir
                    .param_list(data.params)
                    .iter()
                    .map(|&id| lower.param(id))
                    .collect();

                let contract = data
                    .contract
                    .as_ref()
                    .and_then(|contract| lower.contract(contract))
                    .map(Box::new);

                FunctionRow {
                    symbol: u32::try_from(index).expect("fewer than 4G symbols in one file"),
                    params,
                    ty,
                    doc_ty,
                    returns_by_reference: data.returns_by_reference,
                    contract,
                    reads_own_arguments: data.reads_own_arguments,
                    is_no_discard: data.is_no_discard,
                    is_deprecated: data.is_deprecated,
                }
            })
            .collect()
    }

    /// Builds one entry per declared class: its resolved relations, its trait adaptations, and its
    /// own members.
    ///
    /// Relations are resolved here rather than on demand because resolution depends only on the
    /// file's own namespace and imports — not on what else exists — so the answer cannot go stale
    /// when another file changes. Class-like names have no global fallback, so there is exactly one
    /// candidate per relation.
    pub(crate) fn collect_classes(
        interner: &mut Interner,
        types: &mut TypeTable,
        scope: &FileScope,
        hir: &FileHir,
    ) -> Vec<ClassSkeleton> {
        hir.classes()
            .map(|(id, class)| {
                let namespace = scope.scope_of(class.namespace);
                let mut resolve_one = |name_ref_id: phrost_hir::NameRefId| {
                    let name_ref = hir.name_ref(name_ref_id);
                    let resolution = namespace.resolve(
                        name_ref.path.as_str(),
                        name_ref.anchor,
                        ImportKind::ClassLike,
                    );
                    ClassRef {
                        fqn: interner.name(resolution.primary().fqn()),
                        range: name_ref.range,
                    }
                };
                let mut resolve = |list| {
                    hir.name_ref_list(list)
                        .iter()
                        .map(|&id| resolve_one(id))
                        .collect::<Vec<_>>()
                };

                let extends = resolve(class.extends);
                let implements = resolve(class.implements);
                let uses = resolve(class.uses);
                let mixins = hir
                    .type_ref_list(class.mixins)
                    .iter()
                    .filter_map(|&id| mixin_name(hir, id))
                    .map(&mut resolve_one)
                    .collect::<Box<[_]>>();
                let inheritors = hir
                    .type_ref_list(class.inheritors)
                    .iter()
                    .filter_map(|&id| mixin_name(hir, id))
                    .map(&mut resolve_one)
                    .collect::<Box<[_]>>();
                let (related, mixin_count) = ClassSkeleton::relate(mixins, inheritors);

                let adaptations = hir
                    .adaptation_list(class.trait_adaptations)
                    .iter()
                    .map(|&id| {
                        let data = hir.trait_adaptation(id);
                        TraitAdaptation {
                            trait_fqn: data.trait_name.map(|name| resolve_one(name).fqn),
                            method: data.method.clone(),
                            method_range: data.method_range,
                            kind: match &data.kind {
                                phrost_hir::TraitAdaptationKind::Precedence { excluded } => {
                                    TraitAdaptationKind::Precedence {
                                        excluded: hir
                                            .name_ref_list(*excluded)
                                            .iter()
                                            .map(|&id| resolve_one(id).fqn)
                                            .collect(),
                                    }
                                }
                                phrost_hir::TraitAdaptationKind::Alias {
                                    alias,
                                    visibility,
                                    ..
                                } => TraitAdaptationKind::Alias {
                                    alias: alias.clone(),
                                    visibility: *visibility,
                                },
                            },
                        }
                    })
                    .collect();

                let mut lower = TypeLowerer {
                    hir,
                    namespace,
                    interner,
                    types,
                };
                let members = hir
                    .member_list(class.members)
                    .iter()
                    .map(|&id| {
                        let data = hir.member(id);
                        MemberRow {
                            // Interned rather than cloned, because the HIR may have been lowered
                            // against another interner -- see `ingest_lowered`. A cloned `Arc` reads
                            // identically and is a second allocation of a string the project has
                            // hundreds of thousands of.
                            name: lower.interner.name(data.name.as_str()),
                            reads_own_arguments: data.reads_own_arguments,
                            returns_no_value: data.returns_no_value,
                            kind: match data.kind {
                                phrost_hir::MemberKind::Method => MemberKind::Method,
                                phrost_hir::MemberKind::Property => MemberKind::Property,
                                phrost_hir::MemberKind::ClassConstant => MemberKind::ClassConstant,
                                phrost_hir::MemberKind::EnumCase => MemberKind::EnumCase,
                            },
                            visibility: data.visibility,
                            set_visibility: data.set_visibility,
                            doc_ty_from_body: data.type_from_body,
                            doc_ty_refused: data.doc_type_refused,
                            modifiers: member_modifiers(data.modifiers),
                            // Resolved once, at ingest, into the project's shared type table.
                            // Resolution depends only on this file's imports, so it cannot go stale;
                            // and because the table interns, a few thousand distinct types cover a
                            // project's hundreds of thousands of members.
                            ty: lower.lower_optional(data.type_ref),
                            doc_ty: lower.lower_optional(data.doc_type_ref),
                            params: hir
                                .param_list(data.params)
                                .iter()
                                .map(|&id| lower.param(id))
                                .collect(),
                            name_range: data.name_range,
                            full_range: data.full_range,
                            docblock_range: data.docblock.map(|id| hir.docblock(id).range),
                            contract: data
                                .contract
                                .as_ref()
                                .and_then(|contract| lower.contract(contract))
                                .map(Box::new),
                            from_docblock: data.from_docblock,
                            ty_from_value: data.ty_from_value,
                        }
                    })
                    .collect();

                ClassSkeleton {
                    fqn: scope
                        .symbol_of(DeclarationSource::Class(id))
                        .map_or_else(|| class.name.clone(), |symbol| symbol.fqn.clone()),
                    kind: match class.kind {
                        phrost_hir::ClassKind::Class => ClassKind::Class,
                        phrost_hir::ClassKind::Interface => ClassKind::Interface,
                        phrost_hir::ClassKind::Trait => ClassKind::Trait,
                        phrost_hir::ClassKind::Enum => ClassKind::Enum,
                    },
                    is_abstract: class.modifiers.is_abstract,
                    enum_backing: lower.lower_optional(class.enum_backing),
                    is_final: class.modifiers.is_final,
                    is_readonly: class.modifiers.is_readonly,
                    is_attribute: class.modifiers.is_attribute,
                    is_deprecated: class.modifiers.is_deprecated,
                    extends,
                    implements,
                    uses,
                    adaptations,
                    members,
                    templates: hir
                        .template_list(class.templates)
                        .iter()
                        .map(|&id| {
                            let data = hir.template(id);
                            TemplateRow {
                                name: lower.interner.name(data.name.as_str()),
                                bound: lower.lower_optional(data.bound),
                            }
                        })
                        .collect(),
                    supertype_arguments: hir
                        .type_ref_list(class.supertype_arguments)
                        .iter()
                        .chain(
                            // A `@mixin Collection<Item>` is both: a supertype for lookup and an
                            // argument for one. Only the parameterised ones -- a bare `@mixin Other`
                            // has nothing to supply.
                            hir.type_ref_list(class.mixins).iter().filter(|&&id| {
                                matches!(hir.type_ref(id), phrost_hir::TypeRefData::Generic { .. })
                            }),
                        )
                        .map(|&id| lower.lower(id))
                        .collect(),
                    related,
                    mixin_count,
                }
            })
            .collect()
    }
}
