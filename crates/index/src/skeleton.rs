use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use phrost_defmap::{DeclarationSource, FileScope};
use phrost_hir::{FileHir, ImportKind};
use phrost_lower::KeyedAttributes;
use phrost_model::{FileId, Interner, Name, NameKey, SourceOrigin, SymbolKind};
use phrost_model::{TextRange, short_name};
use phrost_sema::{
    ClassFacts, ClassKind, ClassRef, ClassSource, FlattenMemo, MemberKind, MemberModifiers,
    MemberRow, MemberTable, TraitAdaptation, TraitAdaptationKind,
};
use phrost_ty::TypeTable;
use phrost_vfs::{FileFingerprint, FileStamp, SourceText};
use rustc_hash::FxHashMap;

use crate::{
    dispatch::DispatchRow,
    function::FunctionRow,
    owners::{CatalogKey, Declarer, OwnerCatalog},
    returns::ReturnContracts,
    state::IndexState,
    types::TypeLowerer,
};

mod collect;
mod discovery;
mod flattened;
mod ingest;
mod memory;
mod ranking;
mod rows;
mod templates;

pub(crate) use flattened::*;
pub use memory::*;
pub use rows::*;
pub use templates::*;

/// What one file said that its rows do not hold: what only its bodies and kept defaults could
/// state, and which travels through the codec because a warm start never lowers anything again.
///
/// One value rather than one argument per list, because every list has to take the same three
/// routes -- lowered, cached, adopted -- and an argument list that grows by one at each new kind is
/// three call sites to remember.
#[derive(Default)]
pub(crate) struct Said {
    pub(crate) dispatches: Box<[DispatchRow]>,
    pub(crate) tables: Box<[crate::tables::FoundTable]>,
    pub(crate) stated: Box<[crate::StatedTable]>,
    pub(crate) renders: Box<[crate::RenderSite]>,
    pub(crate) configured_this: Box<[crate::ConfiguredThis]>,
    pub(crate) schema: crate::schema::FileSchema,
    pub(crate) class_defaults: Box<[crate::class_defaults::ClassDefault]>,
    pub(crate) constructions: Box<[crate::constructions::ConstructionSite]>,
    pub(crate) macros: Box<[crate::macros::MacroSite]>,
}

/// The project-wide skeleton: what every file declares, and how those declarations relate.
///
/// Lean on purpose. It holds declared names, import scopes, inheritance edges, and the ranges
/// needed to navigate to a declaration — and no source text, no parse trees, and no expression
/// bodies. That is what keeps resident memory a function of how much code the project has rather
/// than how large its `vendor/` directory is.
///
/// It is also the reason there is no fallback path anywhere above: a definition range is kept for
/// every declaration in every file, including vendor, so "the index has no answer" always means
/// the symbol genuinely is not declared, never that the answer was not retained.
#[derive(Debug)]
pub struct ProjectSkeleton {
    /// Project root, for turning a stored path into the short one a person reads.
    ///
    /// Kept once rather than storing a relative path per file: one path per file is enough, and it
    /// has to be the absolute one because reading a file needs it.
    root: Option<PathBuf>,
    /// Name storage for the whole project, so one name is one allocation.
    interner: Interner,
    /// Type storage for the whole project, for the same reason and with the same effect: a member
    /// carries a `TypeId` into this rather than its own copy of `?string`.
    types: TypeTable,
    /// What the engine binds in every scope, and what each one holds.
    ///
    /// Ids into [`Self::types`], so the two travel together: a skeleton that adopts another's
    /// table has to take its map with it or every id means something else. See
    /// [`crate::superglobals`] for why this is a table here rather than a stub file.
    superglobals: FxHashMap<Name, phrost_ty::TypeId>,
    /// The `array{...}` each property table describes, and the list of one per row, interned.
    ///
    /// Beside [`Self::superglobals`] and rebuilt for exactly the reason [`Self::adopt`] states
    /// about them: an id is an index into the table it was interned in, and adopting replaces that
    /// table. The tables themselves live in `returns`, which adopting deliberately keeps -- so
    /// these are the derived half and are made again whenever the type table is.
    property_shapes: FxHashMap<(Box<str>, Box<str>), PropertyShape>,
    files: crate::file_table::FileTable,
    owners: OwnerCatalog,
    state: IndexState,
    /// What a framework knows about a declaration that the declaration gets wrong.
    ///
    /// Installed from above and never derived from a file, which is why [`Self::adopt`] keeps it
    /// across a reload while replacing everything that is.
    returns: ReturnContracts,
    /// Where the autoloader maps a namespace to. See [`Self::file_scope_is_private`].
    source_roots: Vec<std::path::PathBuf>,
    /// The same directories with the namespace each stands for -- see
    /// [`Self::permitted_namespaces`].
    namespace_rules: Vec<(Box<str>, std::path::PathBuf)>,
    /// The same rules by namespace, without its trailing separator: indices into
    /// [`Self::namespace_rules`]. See [`Self::autoloads`].
    rules_by_namespace: rustc_hash::FxHashMap<Box<str>, Vec<usize>>,
    /// Directories holding code the project reads and does not own, the package manager's and a
    /// framework's alike: nothing is written into one. Installed from above, like the rules.
    dependency_paths: Vec<std::path::PathBuf>,
    /// Namespace segments whose classes a framework finds by scanning -- see
    /// `FrameworkProvider::discovered_namespaces`. Set with the other contributions and never
    /// cached, like the rules beside it.
    /// Whether composer calls this package a `project` rather than something with consumers.
    ///
    /// Set with the other contributions and never cached. Asked by the one check whose answer
    /// inverts on it: what nothing here calls is dead code in an application and the public API
    /// in a library.
    is_an_application: bool,
    /// The oldest PHP the project says it runs on, from composer's `require`.
    ///
    /// Set with `is_an_application` and never cached. Asked by the rules PHP changed between
    /// versions, which speak on the oldest runtime the code has to load on -- and say what they
    /// always said where nothing names one.
    php_floor: Option<phrost_model::PhpVersion>,
    discovered_namespaces: Vec<Box<str>>,
    /// Supertypes whose subclasses a framework instantiates -- see `discovered_supertypes`.
    discovered_supertypes: Vec<Box<str>>,
    /// Supertypes whose subclasses a framework *runs*, catching what they throw -- see
    /// `runs_and_catches`. Apart from the list above because the two say different things: one is
    /// about a class being built and this is about its exceptions having no caller to be told to.
    run_supertypes: Vec<Box<str>>,
    /// Where a framework keeps the tests of one of its packages. Contributed, never cached.
    test_layouts: Vec<TestLayout>,
    /// Methods a framework calls on a new instance before anything else -- `(class, method)`, see
    /// `initializing_methods`.
    initializing_methods: Vec<(Box<str>, Box<str>)>,
    /// Prefixes that make a string literal name a method of the class it is written in -- see
    /// `own_method_prefixes`. Drupal's `'::districtCallback'` is the one that exists.
    own_method_prefixes: Vec<Box<str>>,
    /// Calls on a test double whose string argument names a method of what it stands in for -- see
    /// `stand_in_methods`.
    stand_in_methods: Vec<StandInMethod>,
    /// Calls whose string argument names a key a sibling method writes into an array -- see
    /// `built_keys`.
    built_keys: Vec<BuiltKey>,
    /// Supertypes whose subclasses answer names no declaration holds -- see `dynamic_members`.
    ///
    /// A third list on the same climb and apart from the two above for the same reason: what a
    /// framework says about one hierarchy can be three different things.
    dynamic_supertypes: Vec<Box<str>>,
    /// Where the project's configuration names a class -- see [`ConfigSite`](crate::ConfigSite).
    ///
    /// Beside the namespace rules and not in the file table, and re-derived at every start for the
    /// same reason they are: it is cheap, and a stored copy is a thing `adopt` has to remember.
    config_sites: Vec<crate::ConfigSite>,
    /// Every word the project's own templates write, with the getter spellings of each.
    ///
    /// Installed rather than derived, like [`Self::config_sites`] beside it: both are read from
    /// files the index never holds. See `Workspace::install_template_words` for what a word buys
    /// and why it is a word rather than a call.
    template_words: std::collections::HashSet<Box<str>>,
    /// Where the project's own templates render another by a name written in them -- an `include`,
    /// an `embed`, an `extends` -- as the including template and the name. Installed beside
    /// [`Self::template_words`] from the same read, for the same reason it is not cached.
    twig_includes: Vec<(std::sync::Arc<Path>, Box<str>)>,
    /// The house style this project's code is written in, by the name a framework gave it.
    ///
    /// Configuration, like the contracts beside it: it describes the project rather than any file,
    /// so it survives a re-index and is not carried across from a loaded one.
    style: Option<Box<str>>,
    /// Global names a framework's loader `class_alias`es at start, folded, to the class each names.
    ///
    /// Configuration, so kept across `adopt` -- and text rather than interned names for the reason
    /// the contracts are: adopting replaces the interner. See [`Self::class_declarers`].
    class_aliases: FxHashMap<Box<str>, Box<str>>,
    /// Template languages read as the PHP they hold: a file-name ending, and what turns the
    /// template into PHP of the same length. Configuration, so kept across `adopt`. See
    /// [`Self::as_php`].
    pub(crate) template_dialects: Vec<TemplateDialect>,
    /// Which attributes lowering keeps a positional string literal for.
    ///
    /// Configuration for the same reason as the contracts above -- it is derived from which
    /// frameworks are present, not from any file -- and it has to reach lowering, because a
    /// declaration a file did not have lowered is a key the catalog never hears about.
    pub(crate) keyed_attributes: KeyedAttributes,
    /// Flattened member tables kept from one request to the next.
    ///
    /// `IndexView` memoizes them for one request, which is where a single pass asks about `$this`
    /// hundreds of times. Across requests it is the same few classes again -- every Drupal form
    /// flattens `FormBase` and everything above it, and a diagnostics publish on each keystroke
    /// built the same tables every time. Measured on `check` over 1 711 files, flattening was a
    /// fifth of the pass.
    ///
    /// Kept here rather than in the workspace because this is where a class changes: `install` and
    /// `retract` know which classes a file declared, and a table records the classes it was built
    /// from, so the two meet in one place and nothing has to remember to clear it. A `Mutex`
    /// because requests read the skeleton under a shared lock; it is taken for a lookup and never
    /// held across one.
    flattened: Mutex<FlattenedMemo>,
    /// What the project's own code was seen to *reach*, resolved — see [`Reached`].
    ///
    /// A `Mutex` for the same reason the memo above is one, and it is the same kind of thing:
    /// derived from an analysis somebody was doing anyway, written under a shared lock, and worth
    /// nothing to a cache on disk because the analysis of an old tree says nothing about a new
    /// one. Taken for one file's contribution or one lookup and never held across either.
    reached: Mutex<crate::Reached>,
    /// Every name some declaration in the project returns `never` from.
    ///
    /// A filter in front of a resolution, and it is *exact* rather than a guess: a call can only
    /// leave the function for good if the thing it names is declared to, so a name nothing declares
    /// that way needs no resolution to rule out. Deciding it the other way means reading the
    /// callee's declaration, and finding the callee means resolving its receiver -- a full chain
    /// resolution to learn one bit.
    ///
    /// What the list costs therefore scales with how much a project actually uses `never`, and that
    /// is a property of the project rather than of this design. A codebase built around
    /// `Assert::fail()` and `never`-returning guards puts more names here and resolves more often,
    /// and is still strictly better off than resolving every call. One data point for the shape of
    /// it, not for the rule: a production Drupal checkout declares four in total, two of which
    /// (`die`, `exit`) are syntax and never reach here.
    ///
    /// A `Vec` scanned rather than a set, for the reason [`ReturnContracts::from_argument`] records:
    /// PHP compares these names without regard to case, so a hashed lookup has to fold the name
    /// first, and folding allocates on a path every trailing statement of every block takes. If a
    /// project ever puts enough names here for the scan to show up, that is the point to measure a
    /// folded set against it -- not before.
    ///
    /// Only ever added to. A file that stops declaring one leaves its name behind, which costs one
    /// pointless resolution and can never produce a wrong answer -- the resolution is still the
    /// thing that decides. A superset is the safe direction here, and withdrawing keys is only worth
    /// its complexity where a stale one would be *believed*.
    never_returning: Vec<Name>,
    /// Short names of every class the project binds a closure to -- see `FileSkeleton::bound_scopes`.
    bound_scopes: Vec<Name>,
    /// The names of properties that carry a `set` hook somewhere in the project.
    ///
    /// The suppressor in front of the read-only-property rule. A property whose hooks are a `get`
    /// alone refuses every write -- PHP says `Property C::$name is read-only` -- but a *subclass*
    /// may override the property and add a `set`, and a write through the parent's type then runs.
    /// Verified against PHP 8.5.10 rather than argued.
    ///
    /// So the rule is asked by name, and accumulating rather than withdrawn with the file that
    /// wrote it: both make it suppress more than it must, which is the direction a check about the
    /// *absence* of a declaration has to be wrong in. The same shape and the same justification as
    /// [`Self::bound_scopes`].
    ///
    /// Narrowed to declarations that could actually *be* the override, which is what keeps a common
    /// name from suppressing the rule everywhere: only a class-like that extends something can be a
    /// subclass of the owner, and only a trait can put a `set` into one from the side. A class with
    /// no parent declaring a set-hooked `$name` says nothing about anybody else's `$name`.
    set_hooked: Vec<Name>,
    /// The folded short name of every class declared `#[Attribute]`, sorted.
    ///
    /// The prefilter in front of attribute completion, and the same economics as
    /// [`Self::never_returning`]: `#[` can be followed by any class-like the catalog holds, and the
    /// ones that could *carry* an attribute are 441 of 30 916 on a real checkout. Ranking them
    /// first by walking the catalog and asking each class means a class lookup per name on every
    /// keystroke; naming them outright is a list the size of how many a project declares.
    ///
    /// Sorted rather than in claim order, because files are indexed in parallel and a completion
    /// list that reshuffles between two identical sessions is worse than one that is merely long.
    ///
    /// Only ever added to, for the reason the two lists above record. A class that stops being an
    /// attribute leaves its name here and is offered in front of the others once more; the
    /// projection still asks its skeleton before believing it, so a stale name costs one lookup and
    /// cannot produce a wrong row.
    attributes: Vec<NameKey>,
    /// The names of callables carrying an `@phpstan-assert-if-true`/`-if-false` about an
    /// *argument*, for the same reason and with the same economics as [`Self::never_returning`].
    ///
    /// The question this answers is asked of every `if (f($x))` in a project: is `f` worth building
    /// a narrowing root for. Answered by resolution it is a declaration lookup per guard, and the
    /// answer is no for nearly all of them -- so it is a name scan, and what it costs scales with
    /// how much a project documents its guards rather than with how many it writes. A production
    /// WordPress checkout puts two names here.
    ///
    /// Argument assertions only, and only the suffixed forms. A tag about the *receiver* is read
    /// through [`crate::PathRoot::Asserted`], which names the method and needs no gate -- the
    /// receiver is the narrowed value, so there is nothing to guess. An unsuffixed `@phpstan-assert`
    /// is applied at the call site itself and never through a guard.
    ///
    /// Only ever added to, for the reason the list above records: a superset costs one pointless
    /// lookup and can never produce a wrong answer, because the declaration is still what decides.
    asserting_arguments: Vec<Name>,
    /// The names of methods that say what their receiver holds once they return --
    /// `@phpstan-self-out`, `@phpstan-this-out` and their spellings -- for the same reason and with
    /// the same economics as [`Self::never_returning`].
    ///
    /// The question this answers is asked of every call statement on every value a body resolves:
    /// did `$x->m(...)` change what `$x` is. Answered by resolution it is a receiver and a
    /// declaration looked up per statement, and the answer is no for nearly all of them -- Laravel
    /// writes the tag on seven methods in its whole tree -- so the call-statement index only
    /// records a receiver whose method name is here, and what it costs scales with how many such
    /// methods a project declares rather than with how many calls it writes.
    ///
    /// Only ever added to, for the reason the lists above record: a superset costs one pointless
    /// lookup and can never produce a wrong answer, because the declaration is still what decides.
    receiver_out: Vec<Name>,
    /// The names of methods whose `@assert` tags speak for a member of their receiver --
    /// `@phpstan-assert-if-true !null $this->cacheDirectory` -- with the same economics again.
    ///
    /// Asked of every guard that calls a method on what a narrowed member is reached through:
    /// `if ($config->hasCacheDirectory())` above `$config->cacheDirectory`. That shape is written
    /// constantly and is a tag nearly never, so a guard builds the root that looks the tag up only
    /// for a name here.
    ///
    /// Lowercased and sorted, unlike the lists beside it, because it is asked of every guard that
    /// tests a property or calls a method beside a member subject and PHPUnit alone puts several
    /// hundred names in it: scanned, it cost Symfony's `check --jobs 1` 0.5-0.9 s of 16.
    asserting_members: Vec<Box<str>>,
    /// The names of functions and methods that assert a parameter is `true` or `false` once they
    /// return -- `@psalm-assert true $fact`, PHPUnit's `assertTrue` -- lowercased and sorted like
    /// the list above, with the same economics.
    ///
    /// Asked of every call written as a statement before a read: `holds(null !== $a)` proves what
    /// its condition proves, the way `assert(null !== $a)` does, but only a callee declared that way
    /// says so -- and resolving every statement call's callee to find out was the cost the list
    /// above exists to avoid.
    asserting_conditions: Vec<Box<str>>,
    /// The extension points each file's own calls declare.
    ///
    /// A table keyed by file rather than a field on the file's row, and that is a memory decision
    /// with a number behind it: 30 909 of 30 916 files on a real project have nothing to put in one,
    /// and a slice header per file is a megabyte of empty headers to hold seven rows. Keyed, so a
    /// re-ingest still withdraws exactly what the file claimed rather than scanning -- the mistake
    /// §8 records about `remove_file`.
    ///
    /// Derived from a file's body, so it travels with the files: [`Self::adopt`] takes it, and
    /// [`Self::install`] and [`Self::retract`] are the only writers.
    dispatches: FxHashMap<FileId, Box<[DispatchRow]>>,
    /// The property tables each file's own declarations state, keyed the way `dispatches` is and
    /// for the same reason: they are what a *file* said, so they travel with the files and are
    /// withdrawn with them.
    declared_tables: FxHashMap<FileId, Box<[crate::tables::FoundTable]>>,
    /// The properties each file's classes state in an array they write -- see
    /// [`StatedTable`](crate::StatedTable). Keyed by file for the reason `declared_tables` is, and
    /// beside rather than on the file row so that only a framework's models pay for it.
    stated: FxHashMap<FileId, Box<[crate::StatedTable]>>,
    /// The calls each file of the project's own code makes that render a template by name -- see
    /// [`crate::RenderSite`]. Keyed by file for the reason `stated` is.
    pub(crate) renders: FxHashMap<FileId, Box<[crate::RenderSite]>>,
    /// The calls each file makes naming the class a callee's bound closures run as -- see
    /// [`crate::ConfiguredThis`]. Keyed by file for the reason `renders` is.
    pub(crate) configured_this: FxHashMap<FileId, Box<[crate::ConfiguredThis]>>,
    /// What each file says about the database schema -- see [`crate::schema`]. Keyed by file for
    /// the reason `stated` is.
    pub(crate) schemas: FxHashMap<FileId, crate::schema::FileSchema>,
    /// The tables those add up to, composed on the first question after any of them changed: every
    /// write to `schemas` replaces this with an empty one.
    schema: std::sync::OnceLock<Arc<crate::schema::Schema>>,
    /// The classes each file's property defaults name -- see [`crate::class_defaults`]. Keyed by
    /// file for the reason `stated` is.
    class_defaults: FxHashMap<FileId, Box<[crate::class_defaults::ClassDefault]>>,
    /// The entries each file's kept constructions declare -- see [`crate::constructions`]. Keyed
    /// by file for the reason `stated` is, and holding only the files that declare one.
    constructions: FxHashMap<FileId, Box<[crate::constructions::ConstructionSite]>>,
    /// The methods each file's bodies give classes at runtime -- see [`crate::macros`]. Keyed by
    /// file for the reason `stated` is, and holding only the files that register one, so asking
    /// every one of them is asking a handful.
    macros: FxHashMap<FileId, Box<[crate::macros::MacroSite]>>,
    /// The files declaring a class that composes each trait, keyed by the trait's folded name --
    /// see [`Self::files_using_trait`]. Sorted, so an install finds its place by search.
    ///
    /// What `$this` inside a trait is, is the classes it is composed into, and finding them by
    /// walking the class table cost 10 ms a hover on a Drupal checkout of 31 000 files, every
    /// request: the walk is one pass over every class the project reaches, for an answer that is a
    /// handful of them. Derived from the files, so it travels with them like `dispatches`.
    trait_users: FxHashMap<u64, Vec<FileId>>,
}

/// Written out rather than derived, because one field is built *from* two others: the engine's
/// variable types are interned into this skeleton's own table, so a skeleton assembled any other
/// way would hold ids into a table that does not have them. Deriving it left every
/// `Workspace::default()` -- which is how the server and every test build one -- with a table the
/// engine had never been installed into, and `$_SERVER` untyped in exactly the places it was
/// being measured.
impl Default for ProjectSkeleton {
    fn default() -> Self {
        let mut interner = Interner::default();
        let mut types = TypeTable::default();
        let superglobals = crate::superglobals::install(&mut types, &mut interner);

        Self {
            root: None,
            interner,
            types,
            superglobals,
            property_shapes: FxHashMap::default(),
            files: crate::file_table::FileTable::default(),
            owners: OwnerCatalog::default(),
            state: IndexState::default(),
            returns: ReturnContracts::default(),
            source_roots: Vec::new(),
            namespace_rules: Vec::new(),
            rules_by_namespace: rustc_hash::FxHashMap::default(),
            dependency_paths: Vec::new(),
            config_sites: Vec::new(),
            template_words: std::collections::HashSet::new(),
            twig_includes: Vec::new(),
            is_an_application: false,
            php_floor: None,
            discovered_namespaces: Vec::new(),
            discovered_supertypes: Vec::new(),
            run_supertypes: Vec::new(),
            test_layouts: Vec::new(),
            initializing_methods: Vec::new(),
            dynamic_supertypes: Vec::new(),
            own_method_prefixes: Vec::new(),
            stand_in_methods: Vec::new(),
            built_keys: Vec::new(),
            style: None,
            class_aliases: FxHashMap::default(),
            template_dialects: Vec::new(),
            keyed_attributes: KeyedAttributes::default(),
            flattened: Mutex::default(),
            reached: Mutex::default(),
            never_returning: Vec::new(),
            bound_scopes: Vec::new(),
            set_hooked: Vec::new(),
            attributes: Vec::new(),
            asserting_arguments: Vec::new(),
            receiver_out: Vec::new(),
            asserting_members: Vec::new(),
            asserting_conditions: Vec::new(),
            dispatches: FxHashMap::default(),
            declared_tables: FxHashMap::default(),
            stated: FxHashMap::default(),
            renders: FxHashMap::default(),
            configured_this: FxHashMap::default(),
            schemas: FxHashMap::default(),
            schema: std::sync::OnceLock::new(),
            class_defaults: FxHashMap::default(),
            constructions: FxHashMap::default(),
            macros: FxHashMap::default(),
            trait_users: FxHashMap::default(),
        }
    }
}

/// The two interned types a property table describes.
///
/// Both, because the two readings of one table are asked at different links of a chain and neither
/// can be derived from the other without the table open for writing: `->value` wants the property
/// and `getValue()` wants a list of the whole shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PropertyShape {
    /// `array{date: string, rate: float}` -- only for a table that says it is complete.
    pub one: phrost_ty::TypeId,
    /// `array<int, array{...}>`, which is what one row per delta is.
    pub rows: phrost_ty::TypeId,
}

/// Whether `path` is inside the directory `root`, compared as bytes.
///
/// `Path::starts_with` is component-wise, and a component walk over 849 autoload roots for every
/// file checked was 15 % of a diagnostics pass -- two checks ask this of every file, and both were
/// spending their whole time in it. Both paths here are absolute and spelled the same way, by the
/// same code, so a byte prefix with a separator after it answers the same question.
fn lies_under(path: &Path, root: &Path) -> bool {
    let (path, root) = (
        path.as_os_str().as_encoded_bytes(),
        root.as_os_str().as_encoded_bytes(),
    );
    path.len() > root.len()
        && path.starts_with(root)
        && (std::path::is_separator(path[root.len()] as char)
            || root
                .last()
                .is_some_and(|last| std::path::is_separator(*last as char)))
}

impl ProjectSkeleton {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fixes the project root, which is what display paths are relative to.
    pub fn set_root(&mut self, root: impl Into<PathBuf>) {
        self.root = Some(root.into());
    }

    /// The project root, which stored paths are relative to.
    pub fn root(&self) -> Option<&PathBuf> {
        self.root.as_ref()
    }

    /// Every file, in a deterministic order, for writing them to a cache.
    pub(crate) fn files_in_path_order(&self) -> Vec<(FileId, &FileSkeleton)> {
        let mut files = self
            .files
            .iter()
            .map(|(&file, entry)| (file, entry))
            .collect::<Vec<_>>();
        files.sort_by_key(|(_, entry)| entry.path());
        files
    }

    /// Rebuilds a skeleton from what a cache held.
    ///
    /// The catalog is not restored, it is *re-derived*: every file claims its names through the same
    /// method a fresh ingest uses. Storing it would be storing the same fact twice, and that is how a
    /// cached index comes to resolve a name the built one does not.
    pub(crate) fn from_cache(
        root: Option<PathBuf>,
        mut interner: Interner,
        mut types: TypeTable,
        file_count: usize,
    ) -> Self {
        // Re-derived rather than stored, and free: the table interns, so every one of these
        // nodes is already in what the cache handed back and asking for it again returns the same
        // id. Rebuilt rather than carried because an id means an index into *this* table.
        let superglobals = crate::superglobals::install(&mut types, &mut interner);
        Self {
            root,
            interner,
            types,
            superglobals,
            property_shapes: FxHashMap::default(),
            // Sized for what the cache says it holds. Grown by doubling from empty, the table for
            // thirty thousand files passed through fifteen sizes and freed each -- and macOS keeps a
            // freed region that large rather than returning it, so a warm server carried the last
            // few of them as dirty memory for its whole life.
            files: crate::file_table::FileTable::with_capacity(file_count),
            owners: OwnerCatalog::default(),
            state: IndexState::Loading,
            // Empty because a cache holds what files said, and this is not that. Whoever loads one
            // installs it, through `adopt`.
            returns: ReturnContracts::default(),
            source_roots: Vec::new(),
            namespace_rules: Vec::new(),
            rules_by_namespace: rustc_hash::FxHashMap::default(),
            dependency_paths: Vec::new(),
            config_sites: Vec::new(),
            template_words: std::collections::HashSet::new(),
            twig_includes: Vec::new(),
            is_an_application: false,
            php_floor: None,
            discovered_namespaces: Vec::new(),
            discovered_supertypes: Vec::new(),
            run_supertypes: Vec::new(),
            test_layouts: Vec::new(),
            initializing_methods: Vec::new(),
            dynamic_supertypes: Vec::new(),
            own_method_prefixes: Vec::new(),
            stand_in_methods: Vec::new(),
            built_keys: Vec::new(),
            style: None,
            class_aliases: FxHashMap::default(),
            template_dialects: Vec::new(),
            keyed_attributes: KeyedAttributes::default(),
            flattened: Mutex::default(),
            reached: Mutex::default(),
            never_returning: Vec::new(),
            bound_scopes: Vec::new(),
            set_hooked: Vec::new(),
            attributes: Vec::new(),
            asserting_arguments: Vec::new(),
            receiver_out: Vec::new(),
            asserting_members: Vec::new(),
            asserting_conditions: Vec::new(),
            dispatches: FxHashMap::default(),
            declared_tables: FxHashMap::default(),
            stated: FxHashMap::default(),
            renders: FxHashMap::default(),
            configured_this: FxHashMap::default(),
            schemas: FxHashMap::default(),
            schema: std::sync::OnceLock::new(),
            class_defaults: FxHashMap::default(),
            constructions: FxHashMap::default(),
            macros: FxHashMap::default(),
            trait_users: FxHashMap::default(),
        }
    }

    fn lock_reached(&self) -> std::sync::MutexGuard<'_, crate::Reached> {
        // Not poisoned for the reason the memo below is not: a contained panic mid-record leaves
        // one file's counts short, which the next analysis of that file corrects, where poisoning
        // would turn it into a second failure that never corrects.
        self.reached
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes on what analysing one file found it reaches.
    ///
    /// Under a *shared* lock on the workspace, like every other read: this is derived state, and
    /// the analysis that produced it was being done anyway -- see [`Reached`](crate::Reached).
    pub fn record_reached(&self, file: FileId, reaches: crate::Reaches) {
        self.lock_reached().record(file, reaches);
    }

    /// Whether anything in the project reaches this member of this class.
    ///
    /// Meaningless until [`Self::reached_is_complete`], which is what says every file has had its
    /// say: before that an absence means "not swept yet" and reading it as "dead" would report
    /// most of a project.
    pub fn member_is_reached(&self, owner: &str, name: &str) -> bool {
        self.lock_reached().holds(owner, name)
    }

    /// Whether anything outside its own file names this class -- see [`Reached`](crate::Reached).
    pub fn class_is_reached(&self, fqn: &str) -> bool {
        self.lock_reached().holds_class(fqn)
    }

    pub fn reached_is_complete(&self) -> bool {
        self.lock_reached().is_complete()
    }

    /// Said once a pass has covered every file the project owns.
    ///
    /// Answers whether this was the call that completed it, so the caller can republish the
    /// buffers whose answers just got sharper and not on every pass after.
    pub fn mark_reached_complete(&self) -> bool {
        self.lock_reached().mark_complete()
    }

    /// How many members, classes and loose names are held, for the memory report.
    pub fn reached_counts(&self) -> (usize, usize, usize) {
        self.lock_reached().counts()
    }

    /// Installs one row read from a cache, as `decode` reads it -- rather than after a whole
    /// vector of them has been read, which for a real project is a fourteen-megabyte allocation
    /// that lives for the length of the decode and then joins the freed regions the allocator keeps.
    pub(crate) fn install_cached(&mut self, file: FileId, entry: FileSkeleton, said: Said) {
        self.install(file, entry, said);
    }

    /// The reuse table, for the reader that fills it while a cache is decoded.
    pub(crate) fn interner_mut(&mut self) -> &mut Interner {
        &mut self.interner
    }

    /// Forgets every file except the ones listed.
    ///
    /// For a loaded index describing a checkout that has moved on: a file that was deleted has to
    /// leave the catalog with it, or its class keeps resolving to a path that is not there.
    /// Records what the disk said about a file whose rows were just read or confirmed from it.
    ///
    /// Separate from ingesting, because ingesting does not know where the text came from and the
    /// fingerprint is only true of text read from disk. A file the index does not hold is ignored.
    pub fn set_fingerprint(&mut self, file: FileId, fingerprint: Option<FileFingerprint>) {
        if let Some(entry) = self.files.get_mut(&file) {
            entry.fingerprint = fingerprint;
        }
    }

    pub fn retain_files(&mut self, live: &[FileId]) {
        // A set, not `live.contains`: that was a scan of thirty thousand ids for each of thirty
        // thousand files, 130 ms of every warm start spent confirming there was nothing to forget.
        let live: rustc_hash::FxHashSet<FileId> = live.iter().copied().collect();
        let stale = self
            .files
            .keys()
            .copied()
            .filter(|file| !live.contains(file))
            .collect::<Vec<_>>();
        for file in stale {
            self.remove(file);
        }
    }

    /// The project's type table. Every `TypeId` stored in a member row indexes into this.
    /// The type the engine gives a variable it binds itself, if this is one of them.
    pub fn superglobal_type(&self, name: &str) -> Option<phrost_ty::TypeId> {
        self.superglobals.get(name).copied()
    }

    /// Interns the `array{...}` every complete property table describes, and the list of it.
    ///
    /// Called from the two places the type table is established: after a framework's tables are
    /// installed, and at the end of [`Self::adopt`], which replaces the table an id indexes into.
    /// Missing either leaves ids pointing at a table that is gone -- the trap [`Self::adopt`]
    /// states for `superglobals` two lines from here, and the same answer.
    ///
    /// Only a complete table gets one: a shape claims that the names it lists are the names there
    /// are, and a partial table would state a type narrower than the truth. Such a table still
    /// answers for a property it holds, which is a different question and a different reader.
    pub fn intern_property_shapes(&mut self) {
        self.property_shapes.clear();
        // Owned, because the loop below holds the type table mutably and a borrow of `self`
        // would be the same borrow.
        let tables = self.returns.complete_tables();
        for (catalog, kind, properties) in tables {
            let fields: Vec<phrost_ty::TypeId> = properties
                .iter()
                .map(|(name, holds)| {
                    let ty = match holds {
                        Some(holds) => self.types.builtin(*holds),
                        // A property whose type the declaration does not state in PHP's own
                        // vocabulary. The key is there and nothing is claimed about it, which is
                        // what `mixed` says.
                        None => self.types.builtin(phrost_model::BuiltinTy::Mixed),
                    };
                    let name = self.interner.name(name);
                    self.types.field(name, false, ty)
                })
                .collect();
            // Sealed: the table is complete, so it names every property a row holds.
            let one = self.types.shape(&fields, false);
            let array = self.types.builtin(phrost_model::BuiltinTy::Array);
            let int = self.types.builtin(phrost_model::BuiltinTy::Int);
            let rows = self.types.generic(array, &[int, one]);
            self.property_shapes
                .insert((catalog, kind), PropertyShape { one, rows });
        }
    }

    /// The shape one key of `catalog` describes, through the kind it is of.
    ///
    /// The same two lookups [`ReturnContracts::property_table`] makes, and only for a table that
    /// says it is complete.
    pub fn property_shape(&self, catalog: &str, key: &str) -> Option<PropertyShape> {
        let kind = self.returns.catalog_kind(catalog, key)?;
        // Scanned rather than hashed on a borrowed pair, which would need an owned key made per
        // read. A few hundred rows, asked once per read of such a property.
        self.property_shapes
            .iter()
            .find(|((held, named), _)| &**held == catalog && &**named == kind)
            .map(|(_, shape)| *shape)
    }

    pub fn types(&self) -> &TypeTable {
        &self.types
    }

    /// Contracts a framework states about what a member returns.
    pub fn returns(&self) -> &ReturnContracts {
        &self.returns
    }

    /// Records that `class`'s `@method` tags were generated from `source`'s methods.
    pub fn add_tag_source(&mut self, class: &str, source: &str) {
        let fqn = self.interner.name(source);
        self.returns.add_tag_source(
            class,
            phrost_sema::ClassRef {
                fqn,
                range: phrost_model::TextRange::default(),
            },
        );
    }

    /// Records a `@mixin` a framework's class behaves as though it wrote -- `Builder<static>` when
    /// `with_static`, the class the call was made on binding the mixin's first template.
    pub fn add_implied_mixin(&mut self, class: &str, mixin: &str, with_static: bool) {
        let name = self.interner.name(mixin);
        let argument = with_static.then(|| {
            let base = self.types.named(name.clone());
            let own = self.types.relative(phrost_model::RelativeTy::Static);
            self.types.generic(base, &[own])
        });
        self.returns.add_implied_mixin(
            class,
            phrost_sema::ClassRef {
                fqn: name,
                range: phrost_model::TextRange::default(),
            },
            argument,
        );
    }

    /// For whoever knows which frameworks the project has. Nothing below this crate does.
    pub fn returns_mut(&mut self) -> &mut ReturnContracts {
        &mut self.returns
    }

    /// Takes on everything another skeleton derived from files, keeping this one's configuration.
    ///
    /// What a cache load and an index reset both need, and the reason they are not an assignment:
    /// replacing the whole struct silently discards anything installed from above, which is how the
    /// previous attempt came to serve a re-bootstrapped project without its framework knowledge --
    /// a failure with no error and no symptom except worse answers.
    ///
    /// Destructured rather than assigned field by field so that a field added later does not
    /// compile until somebody says which side of that line it is on.
    pub fn adopt(&mut self, other: Self) {
        let Self {
            root,
            interner,
            types,
            superglobals,
            // Interned into the table being replaced, so made again below rather than carried.
            property_shapes: _,
            files,
            owners,
            state,
            // Configuration: it describes the project, not what any file said, so what was loaded
            // has nothing to say about it.
            returns: _,
            style: _,
            class_aliases: _,
            template_dialects: _,
            source_roots: _,
            namespace_rules: _,
            rules_by_namespace: _,
            dependency_paths: _,
            config_sites: _,
            template_words: _,
            twig_includes: _,
            is_an_application: _,
            php_floor: _,
            discovered_namespaces: _,
            discovered_supertypes: _,
            run_supertypes: _,
            test_layouts: _,
            initializing_methods: _,
            dynamic_supertypes: _,
            own_method_prefixes: _,
            stand_in_methods: _,
            built_keys: _,
            keyed_attributes: _,
            // Built by requests against the old tables, so it goes with them.
            flattened: _,
            // Recorded by analysing the files being replaced, so likewise -- and it starts
            // incomplete, which is what stops a report speaking before the new tree is swept.
            reached: _,
            // Derived from the files, so they travel with them. A loaded index built both while
            // reading them back, which is why `install` is the one place a file enters the table.
            never_returning,
            bound_scopes,
            set_hooked,
            attributes,
            asserting_arguments,
            receiver_out,
            asserting_members,
            asserting_conditions,
            dispatches,
            declared_tables,
            stated,
            renders,
            configured_this,
            schemas,
            // Composed from the files, so composed again from the adopted ones.
            schema: _,
            class_defaults,
            constructions,
            macros,
            trait_users,
        } = other;

        self.lock_flattened().tables.clear();
        self.root = root;
        self.interner = interner;
        self.types = types;
        // With the table, never rebuilt: an id is an index into the table it was interned in, and
        // the one being adopted is not the one these were made from.
        self.superglobals = superglobals;
        self.files = files;
        self.never_returning = never_returning;
        self.bound_scopes = bound_scopes;
        self.set_hooked = set_hooked;
        self.attributes = attributes;
        self.asserting_arguments = asserting_arguments;
        self.receiver_out = receiver_out;
        self.asserting_members = asserting_members;
        self.asserting_conditions = asserting_conditions;
        self.dispatches = dispatches;
        self.declared_tables = declared_tables;
        self.stated = stated;
        self.renders = renders;
        self.configured_this = configured_this;
        self.schemas = schemas;
        self.schema = std::sync::OnceLock::new();
        self.class_defaults = class_defaults;
        self.constructions = constructions;
        self.macros = macros;
        self.trait_users = trait_users;
        self.owners = owners;
        self.state = state;

        // The keys the adopted files carry, claimed again into *this* skeleton's table.
        //
        // A loaded index claimed them into its own, and that table is the one thing not carried
        // over -- which is right, because the contracts saying *which* attribute is a key are
        // configuration and live here, installed before anything was loaded. But the claims are not
        // configuration, so they have to be made again. Skipping this leaves a warm start resolving
        // no entity type at all while a cold one resolves every one.
        //
        // Through [`Self::catalog_claims`] and not a reader chosen here, because this loop asked for
        // the declared keys by name and there are three kinds: a warm start held every key an
        // attribute named and none that a declaration spelled or that a function's own name carried.
        let claimed = self
            .files
            .iter()
            .map(|(file, entry)| (*file, self.catalog_claims(entry.scope())))
            .collect::<Vec<_>>();
        for (file, claims) in claimed {
            for claim in claims {
                claim.into_table(&mut self.returns, file);
            }
        }

        // And the extension points the adopted files dispatch, for the same reason: the rules
        // saying which method dispatches are configuration and live here, but what each file
        // dispatched is not, and the contract table holding the claims is the one thing not
        // carried over.
        let dispatched = self
            .dispatches
            .values()
            .flat_map(|rows| rows.iter().cloned())
            .collect::<Vec<_>>();
        for row in dispatched {
            let key = row.call.name.clone();
            self.returns
                .claim_dispatch(&row.catalog, key.as_str(), row.call);
        }

        // The tables the adopted files stated, put into *this* skeleton's contracts.
        //
        // The same reason the catalog claims above are made again, and the same trap: a loaded
        // index added them to its own `returns`, and `returns` is the one thing not carried over --
        // rightly, because the rules saying which declaration states a table are configuration and
        // live here. What the files *said* is not configuration, so it has to be said again. Warm
        // and cold answered differently for as long as this was missing, and only a driven server
        // could see it: `phrost query` and `phrost check` are both cold starts.
        let stated = self
            .declared_tables
            .values()
            .flat_map(|tables| tables.iter().cloned())
            .collect::<Vec<_>>();
        for table in stated {
            self.returns.add_property_table(
                &table.catalog,
                &table.kind,
                table.properties,
                table.complete,
            );
        }

        // Interned into the table this just replaced, so made again against the new one. The same
        // rule `superglobals` states above, arriving from the derived side. After the tables,
        // since it is those it walks.
        self.intern_property_shapes();
    }

    pub fn state(&self) -> IndexState {
        self.state
    }

    /// Declares that every discovered file has been ingested at least once.
    pub fn mark_ready(&mut self) {
        self.state = IndexState::Ready;
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn file(&self, file: FileId) -> Option<&FileSkeleton> {
        self.files.get(&file)
    }

    /// The extension points one file's own calls declare.
    pub fn dispatches_of(&self, file: FileId) -> &[DispatchRow] {
        self.dispatches.get(&file).map_or(&[], |rows| rows)
    }

    /// The property tables a file's own declarations state, for the codec that writes them out.
    pub fn declared_tables_of(&self, file: FileId) -> &[crate::tables::FoundTable] {
        self.declared_tables.get(&file).map_or(&[], |rows| rows)
    }

    /// The properties one file's classes state in an array they write.
    pub fn stated_of(&self, file: FileId) -> &[crate::StatedTable] {
        self.stated.get(&file).map_or(&[], |rows| rows)
    }

    /// The table `class_fqn` itself states, found through the file declaring it.
    /// What `file` says about the database schema -- see [`crate::schema`].
    pub fn schema_of(&self, file: FileId) -> Option<&crate::schema::FileSchema> {
        self.schemas.get(&file)
    }

    /// The tables the project's migrations leave, composed once per change to any of them.
    pub fn schema(&self) -> Arc<crate::schema::Schema> {
        Arc::clone(self.schema.get_or_init(|| Arc::new(self.compose_schema())))
    }

    /// The class `file`'s declaration of `class_fqn` names in the default of `property`.
    pub fn class_default(&self, file: FileId, class_fqn: &str, property: &str) -> Option<&str> {
        self.class_defaults
            .get(&file)?
            .iter()
            .find(|kept| {
                kept.declarer.eq_ignore_ascii_case(class_fqn) && &*kept.property == property
            })
            .map(|kept| &*kept.class)
    }

    /// Every macro `file` registers -- for the codec and the dump.
    pub fn macros_of(&self, file: FileId) -> &[crate::macros::MacroSite] {
        self.macros.get(&file).map_or(&[], |kept| kept)
    }

    /// Every registration of a macro, wherever it was made.
    pub fn macros(&self) -> impl Iterator<Item = &crate::macros::MacroSite> {
        self.macros.values().flat_map(|sites| sites.iter())
    }

    /// Every registration of a macro called `name`, wherever it was made, with the file it is in.
    pub fn macros_named<'s>(
        &'s self,
        name: &'s str,
    ) -> impl Iterator<Item = (FileId, &'s crate::macros::MacroSite)> + 's {
        self.macros.iter().flat_map(move |(file, sites)| {
            sites
                .iter()
                .filter(move |site| site.name.as_str().eq_ignore_ascii_case(name))
                .map(move |site| (*file, site))
        })
    }

    /// Every class a property default in `file` names -- for the codec and the dump.
    pub fn class_defaults_of(&self, file: FileId) -> &[crate::class_defaults::ClassDefault] {
        self.class_defaults.get(&file).map_or(&[], |kept| kept)
    }

    /// Every entry a construction in `file` declares -- for the codec and the dump.
    pub fn constructions_of(&self, file: FileId) -> &[crate::constructions::ConstructionSite] {
        self.constructions.get(&file).map_or(&[], |kept| kept)
    }

    /// Every entry of `catalog` some construction declares, with the file declaring it, in file
    /// order so two runs list them alike.
    pub fn constructions_in(
        &self,
        catalog: &str,
    ) -> Vec<(FileId, &crate::constructions::ConstructionSite)> {
        let mut found: Vec<_> = self
            .constructions
            .iter()
            .flat_map(|(file, sites)| sites.iter().map(move |site| (*file, site)))
            .filter(|(_, site)| *site.catalog == *catalog)
            .collect();
        found.sort_by_key(|(file, site)| (file.as_raw(), site.key_range.start()));
        found
    }

    /// The table `class_fqn`, declared in `file`, names outright.
    pub fn named_table(&self, file: FileId, class_fqn: &str) -> Option<&str> {
        self.schemas
            .get(&file)?
            .named
            .iter()
            .find(|named| named.class.eq_ignore_ascii_case(class_fqn))
            .map(|named| &*named.table)
    }

    pub fn stated_by(&self, file: FileId, class_fqn: &str) -> Option<&crate::StatedTable> {
        self.stated_of(file)
            .iter()
            .find(|table| table.declarer.eq_ignore_ascii_case(class_fqn))
    }

    /// The table the project's own code states for one kind of `catalog`, wherever it was declared.
    ///
    /// A scan: a project declares a few dozen kinds, and this is asked only once a property read
    /// through a list of that kind has been found at all.
    pub fn table_declaring(&self, catalog: &str, kind: &str) -> Option<&crate::tables::FoundTable> {
        self.declared_tables
            .values()
            .flat_map(|tables| tables.iter())
            .find(|table| &*table.catalog == catalog && &*table.kind == kind)
    }

    /// The table `class_fqn` itself states, found through the file declaring it -- a handful of
    /// entries at most, so no map keyed by class is kept beside the one keyed by file.
    pub fn table_declared_by(
        &self,
        file: FileId,
        class_fqn: &str,
    ) -> Option<&crate::tables::FoundTable> {
        self.declared_tables_of(file)
            .iter()
            .find(|table| table.declarer.eq_ignore_ascii_case(class_fqn))
    }

    /// Records which namespace the autoloader maps each source directory onto.
    ///
    /// The prefix as well as the directory, because two questions are asked of the same fact and
    /// only one of them is about where code lives: whether a file's top level is private, and what
    /// namespace a file under that directory is *required* to declare. A rule with no prefix could
    /// answer the first and not the second.
    pub fn set_namespace_rules(&mut self, rules: Vec<(Box<str>, std::path::PathBuf)>) {
        let mut by_namespace = rustc_hash::FxHashMap::<Box<str>, Vec<usize>>::default();
        for (at, (prefix, _)) in rules.iter().enumerate() {
            by_namespace
                .entry(prefix.trim_end_matches('\\').into())
                .or_default()
                .push(at);
        }
        self.namespace_rules = rules;
        self.rules_by_namespace = by_namespace;
    }

    /// The autoload prefix composer maps onto `directory`, below the project's root: `App\` for
    /// `app`, which is how Laravel finds its application's namespace.
    pub fn namespace_of_directory(&self, directory: &str) -> Option<&str> {
        let wanted = self.root.as_ref()?.join(directory);
        self.namespace_rules
            .iter()
            .find(|(_, mapped)| mapped.components().eq(wanted.components()))
            .map(|(prefix, _)| &**prefix)
    }

    /// Records which namespaces hold classes a framework finds rather than is told about.
    pub fn set_discovered_namespaces(&mut self, segments: Vec<Box<str>>) {
        self.discovered_namespaces = segments;
    }

    pub fn set_is_an_application(&mut self, application: bool) {
        self.is_an_application = application;
    }

    /// Whether composer calls this package an application rather than a library.
    pub fn is_an_application(&self) -> bool {
        self.is_an_application
    }

    pub fn set_php_floor(&mut self, floor: Option<phrost_model::PhpVersion>) {
        self.php_floor = floor;
    }

    /// Whether the oldest PHP the project runs on is at least `version`. No when it names none.
    pub fn php_at_least(&self, version: phrost_model::PhpVersion) -> bool {
        self.php_floor.is_some_and(|floor| floor.at_least(version))
    }

    /// Adds to the list rather than replacing it: `install` runs once per detected provider, and
    /// two frameworks naming base classes are both right. The neighbour below replaces, which is a
    /// trap that sleeps only because one provider uses it today.
    pub fn add_run_supertypes(&mut self, supertypes: impl IntoIterator<Item = Box<str>>) {
        self.run_supertypes.extend(supertypes);
    }

    /// Drops what the providers contributed, for a re-read of the project's configuration.
    pub fn forget_run_supertypes(&mut self) {
        self.run_supertypes.clear();
        self.test_layouts.clear();
        self.initializing_methods.clear();
        self.dynamic_supertypes.clear();
        self.stand_in_methods.clear();
        self.built_keys.clear();
    }

    pub fn add_test_layouts(&mut self, layouts: impl IntoIterator<Item = TestLayout>) {
        self.test_layouts.extend(layouts);
    }

    pub fn test_layouts(&self) -> &[TestLayout] {
        &self.test_layouts
    }

    /// The autoload rules: a namespace prefix and the directory standing for it.
    pub fn namespace_rules(&self) -> &[(Box<str>, std::path::PathBuf)] {
        &self.namespace_rules
    }

    pub fn set_dependency_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        self.dependency_paths = paths;
    }

    /// Whether `path` is inside a directory the project does not own.
    pub fn is_in_a_dependency(&self, path: &std::path::Path) -> bool {
        self.dependency_paths
            .iter()
            .any(|directory| path.starts_with(directory))
    }

    /// Whether an indexed file stands at `path`.
    pub fn holds_path(&self, path: &std::path::Path) -> bool {
        // Spelled once for every file, and then compared as bytes. Comparing two paths walks the
        // components of both, which over 31 000 files was 5 ms for one question.
        let wanted: std::path::PathBuf = self
            .root
            .as_ref()
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .components()
            .collect();
        let whole = self.root.as_ref().map(|root| root.join(&wanted));
        self.files.values().any(|file| {
            let held = file.path.as_os_str();
            held == wanted.as_os_str() || whole.as_ref().is_some_and(|whole| held == whole)
        })
    }

    /// Methods a framework calls on every instance of a class before anything else runs on it.
    pub fn add_initializing_methods(
        &mut self,
        methods: impl IntoIterator<Item = (Box<str>, Box<str>)>,
    ) {
        self.initializing_methods.extend(methods);
    }

    /// Whether a framework calls `method` on a new `class` before anything else runs on it -- so
    /// what it writes is initialised as surely as what a constructor writes.
    pub fn initializes(&self, class: &str, method: &str) -> bool {
        self.initializing_methods.iter().any(|(supertype, named)| {
            named.eq_ignore_ascii_case(method)
                && self.inherits_any_of(class, std::slice::from_ref(supertype))
        })
    }

    pub fn add_dynamic_supertypes(&mut self, supertypes: impl IntoIterator<Item = Box<str>>) {
        self.dynamic_supertypes.extend(supertypes);
    }

    pub fn add_own_method_prefixes(&mut self, prefixes: impl IntoIterator<Item = Box<str>>) {
        self.own_method_prefixes.extend(prefixes);
    }

    pub fn add_stand_in_methods(&mut self, rules: impl IntoIterator<Item = StandInMethod>) {
        self.stand_in_methods.extend(rules);
    }

    /// The calls whose string argument names a method of the test double they are made on.
    pub fn stand_in_methods(&self) -> &[StandInMethod] {
        &self.stand_in_methods
    }

    pub fn add_built_keys(&mut self, rules: impl IntoIterator<Item = BuiltKey>) {
        self.built_keys.extend(rules);
    }

    /// The calls whose string argument names a key a sibling method writes into an array it builds.
    pub fn built_keys(&self) -> &[BuiltKey] {
        &self.built_keys
    }

    /// The method a string names when a framework's own spelling says it is one of this class's.
    ///
    /// `None` for a string that carries no such prefix, which is nearly every string in a project.
    pub fn own_method_named<'a>(&self, written: &'a str) -> Option<&'a str> {
        self.own_method_prefixes
            .iter()
            .find_map(|prefix| written.strip_prefix(&**prefix))
            .filter(|name| !name.is_empty())
    }

    /// Whether this class answers names no declaration holds -- see `dynamic_members`.
    pub fn answers_any_name(&self, fqn: &str) -> bool {
        self.inherits_any_of(fqn, &self.dynamic_supertypes)
    }

    /// Every namespace the autoloader would accept for a file at `path`, most specific first.
    ///
    /// More than one, because PSR-4 roots overlap and composer does not pick between them by
    /// directory. It resolves a *class name*: the longest registered **prefix** the name starts with
    /// decides which directory is looked in, so a file is reachable if **any** rule's prefix and
    /// directory together produce its path. Symfony registers
    /// `Symfony\Runtime\Symfony\Component\ => src/Symfony/Component/Runtime/Internal/` *inside*
    /// `Symfony\Component\ => src/Symfony/Component/`, and its `Runtime/Internal/` files declare
    /// the namespace the second rule wants. Reading only the longest directory reported four of
    /// them as unfindable, which is a claim about composer rather than about the code.
    ///
    /// Most specific first so a caller wanting one answer -- a message suggesting what to declare --
    /// takes the first and gets the same one this used to return.
    ///
    /// Empty for a file under no source root at all -- a script, a template, something in a
    /// classmap. The autoloader never reaches those by name, so there is nothing they must be
    /// called.
    pub fn permitted_namespaces(&self, path: &std::path::Path) -> Vec<String> {
        // The autoload map's directories are absolute and a file's stored path is relative to the
        // project, which is a difference that fails as silence: every `starts_with` answers no and
        // the whole check reports nothing on a project where it should report two files.
        let absolute;
        let path = match path.is_absolute() {
            true => path,
            false => match self.root() {
                Some(root) => {
                    absolute = root.join(path);
                    &absolute
                }
                None => return Vec::new(),
            },
        };

        let Some(parent) = path.parent() else {
            return Vec::new();
        };
        let mut matching: Vec<_> = self
            .namespace_rules
            .iter()
            .filter(|(_, root)| lies_under(path, root))
            .collect();
        matching.sort_by_key(|(_, root)| std::cmp::Reverse(root.as_os_str().len()));

        matching
            .into_iter()
            .filter_map(|(prefix, root)| {
                let mut namespace = prefix.trim_end_matches('\\').to_owned();
                for part in parent.strip_prefix(root).ok()?.components() {
                    namespace.push('\\');
                    namespace.push_str(&part.as_os_str().to_string_lossy());
                }
                Some(namespace)
            })
            .collect()
    }

    /// Records the directories the autoloader maps a namespace onto.
    ///
    /// Configuration, installed once by whoever read composer's map. What it settles is one question
    /// nothing else can: an autoloaded file is reached through `includeFile()`, which is a *function*,
    /// so its top-level variables are local to that call and nobody outside can read or write them.
    /// Every other file is reached by an `include` written somewhere, and there the top level belongs
    /// to whoever wrote it.
    pub fn set_source_roots(&mut self, roots: Vec<std::path::PathBuf>) {
        self.source_roots = roots;
    }

    /// Whether the file's own top level is a scope nothing outside it can share.
    ///
    /// Both halves are needed and neither is about a framework. Under a source root is the
    /// autoloader's territory; declaring a class-like is what makes the autoloader the thing that
    /// loads it -- `src/bootstrap.php` sits under the same root and is `require`d by hand, and its
    /// variables are the caller's.
    pub fn file_scope_is_private(&self, file: FileId) -> bool {
        let Some(entry) = self.file(file) else {
            return false;
        };
        if entry.classes().is_empty() {
            return false;
        }
        let path = entry.path();
        self.source_roots.iter().any(|root| lies_under(path, root))
    }

    /// Records which attributes lowering keeps a positional string literal for.
    ///
    /// Before anything is ingested, like the contracts: a file lowered without the list carries no
    /// literal for it, and re-ingesting it later is what it would take to notice.
    pub fn set_keyed_attributes(&mut self, attributes: KeyedAttributes) {
        self.keyed_attributes = attributes;
    }

    /// The same list, for whoever else lowers a file of this project.
    ///
    /// An open buffer is lowered by the open set rather than here, and the two must agree or opening
    /// a file withdraws the keys it declares -- which is the `open == closed` invariant failing in
    /// the one direction nothing else looks at.
    pub fn keyed_attributes(&self) -> &KeyedAttributes {
        &self.keyed_attributes
    }

    /// Records that the framework's loader gives `class` the global name `alias` at start.
    pub fn add_class_alias(&mut self, alias: &str, class: &str) {
        self.class_aliases.insert(
            alias.trim_start_matches('\\').to_ascii_lowercase().into(),
            class.trim_start_matches('\\').into(),
        );
    }

    /// Records the house style, by the name a framework gave it.
    pub fn set_house_style(&mut self, style: Option<&str>) {
        self.style = style.map(Into::into);
    }

    /// The house style's name, for whoever knows what the names mean.
    pub fn house_style(&self) -> Option<&str> {
        self.style.as_deref()
    }

    pub fn owners(&self) -> &OwnerCatalog {
        &self.owners
    }

    /// The short form of a file's path: relative to the project root when there is one.
    ///
    /// What a person reads in a hover, and what conflict ranking compares. An absolute path would
    /// fill a hover with a home directory and make ranking depend on the checkout location.
    pub fn display_path<'a>(&self, file: &'a FileSkeleton) -> &'a str {
        let path = self
            .root
            .as_ref()
            .and_then(|root| file.path.strip_prefix(root).ok())
            .unwrap_or(&file.path);

        path.to_str().unwrap_or("<non-utf8 path>")
    }

    /// The short path of a file by id.
    pub fn display_path_of(&self, file: FileId) -> Option<&str> {
        Some(self.display_path(self.files.get(&file)?))
    }

    /// Reads a slice of a file from disk.
    ///
    /// Used for text the skeleton deliberately does not retain — docblocks above all. Keeping every
    /// docblock of every vendor class resident is tens of megabytes on a real project, and reading
    /// one file to answer one hover is well inside the budget. The read is not a fallback for a
    /// missing index answer; it is where this particular fact was always going to come from.
    ///
    /// Returns `None` when the file cannot be read or the range does not land on character
    /// boundaries, which is what a stale range looks like.
    pub fn text_slice(&self, file: FileId, range: TextRange) -> Option<String> {
        let entry = self.files.get(&file)?;
        let source = SourceText::read(&entry.path).ok()?;

        source
            .text()
            .get(usize::from(range.start())..usize::from(range.end()))
            .map(str::to_owned)
    }

    /// Every file, for dumping. The caller sorts: id order is discovery order, which no dump may
    /// depend on.
    pub(crate) fn files_by_path(&self) -> Vec<(FileId, &FileSkeleton)> {
        self.files
            .iter()
            .map(|(&file, entry)| (file, entry))
            .collect()
    }

    pub fn interner(&self) -> &Interner {
        &self.interner
    }
}
