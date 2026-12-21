//! The rows a file contributes to the skeleton: one `FileSkeleton` per file and one `ClassSkeleton`
//! per declared class, plus the small row types the class and the project's rules hand around.

use super::*;

/// One file's contribution to the skeleton.
#[derive(Debug)]
pub struct FileSkeleton {
    pub(crate) origin: SourceOrigin,
    pub(crate) stamp: FileStamp,
    /// What the file's metadata said when these rows were read from disk, so a later start can
    /// keep them without reading it again -- see `FileFingerprint`. `None` for rows built from an
    /// editor's buffer, whose text is not what the disk holds: those are hashed next time.
    pub(crate) fingerprint: Option<FileFingerprint>,
    /// Where the file is, absolutely. Reading it needs this; a relative path would not do.
    pub(crate) path: Arc<Path>,
    pub(crate) scope: FileScope,
    pub(crate) classes: Vec<ClassSkeleton>,
    pub(crate) functions: Vec<FunctionRow>,
    /// Every identifier-shaped word the file's text holds, for the project's own files only.
    ///
    /// Held for the reason `strict_types` below is: deriving it means re-reading the file, which
    /// for a closed file is the fallback §1.2 forbids -- and a reference sweep asks it of every
    /// file the project owns, per request. `None` for a dependency and for a stub, which no sweep
    /// reads, and which is also what makes this 1.6 MB rather than most of the index. See
    /// [`WordSet`](crate::WordSet).
    pub(crate) words: Option<crate::words::WordSet>,
    /// Classes this file names as a `Closure::bind` scope, by short name as written.
    ///
    /// Stored rather than derived, for the reason the word set beside it is: it is read out of a
    /// *body*, and a warm start has none. A handful of names on a project that uses the pattern
    /// and empty on one that does not.
    pub(crate) bound_scopes: Box<[Name]>,
    /// Whether the file declared `declare(strict_types=1)`.
    ///
    /// One bit, held here rather than derived on demand, because deriving it means re-reading and
    /// re-parsing the file -- which for a closed file is the fallback §1.2 forbids. It is a
    /// property of the file a *call* is written in, so every file needs it, not only the open one.
    pub(crate) strict_types: bool,
    /// What this file's declarations documented themselves as throwing. See [`ThrownRow`].
    ///
    /// Stored for the reason the two fields above are: it is read out of a docblock, and the index
    /// keeps ranges rather than text, so a *caller* asking what a callee throws would be a disk
    /// read per call site. Empty for almost every file.
    pub(crate) throws: Box<[crate::ThrownRow]>,
    /// The member chains this file's declarations hand back, for the ones that name no type at
    /// all. See [`ReturnedRow`](crate::ReturnedRow).
    pub(crate) returned_paths: Box<[crate::ReturnedRow]>,
    /// What this file's constants' values state. See [`ConstantRow`](crate::constant::ConstantRow).
    pub(crate) constants: Box<[crate::constant::ConstantRow]>,
}

impl FileSkeleton {
    /// Rebuilds one from a cache.
    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per stored field, by design"
    )]
    pub(crate) fn from_parts(
        origin: SourceOrigin,
        stamp: FileStamp,
        fingerprint: Option<FileFingerprint>,
        path: Arc<Path>,
        scope: FileScope,
        classes: Vec<ClassSkeleton>,
        functions: Vec<FunctionRow>,
        words: Option<crate::words::WordSet>,
        bound_scopes: Box<[Name]>,
        strict_types: bool,
        throws: Box<[crate::ThrownRow]>,
        returned_paths: Box<[crate::ReturnedRow]>,
        constants: Box<[crate::constant::ConstantRow]>,
    ) -> Self {
        Self {
            origin,
            stamp,
            fingerprint,
            path,
            scope,
            classes,
            functions,
            words,
            bound_scopes,
            strict_types,
            throws,
            returned_paths,
            constants,
        }
    }

    /// What this file's constants' values state.
    pub fn constants(&self) -> &[crate::constant::ConstantRow] {
        &self.constants
    }

    /// The stated type of the constant a declared symbol refers to.
    pub fn constant_of(&self, symbol: u32) -> Option<&crate::constant::ConstantRow> {
        self.constants
            .iter()
            .find(|row| row.member.is_none() && row.symbol == symbol)
    }

    /// What a class's constant's value is built from, where it is parts -- see
    /// [`ConstantRow::member`](crate::constant::ConstantRow::member).
    pub fn class_constant_value(
        &self,
        owner: &str,
        name: &str,
    ) -> Option<&crate::constant::ConstantValue> {
        self.constants
            .iter()
            .find(|row| {
                row.member.as_ref().is_some_and(|(declared, constant)| {
                    declared.as_str().eq_ignore_ascii_case(owner) && constant.as_str() == name
                })
            })
            .map(|row| &row.value)
    }

    /// What this file's declarations documented themselves as throwing.
    pub fn throws(&self) -> &[crate::ThrownRow] {
        &self.throws
    }

    /// The member chains this file's declarations hand back.
    pub fn returned_paths(&self) -> &[crate::ReturnedRow] {
        &self.returned_paths
    }

    /// The classes this file binds a closure to, by short name.
    pub fn bound_scopes(&self) -> &[Name] {
        &self.bound_scopes
    }

    /// The words the file's text holds, for a project-wide search that must not read it.
    ///
    /// `None` for a file no sweep reads -- a dependency, a stub -- and for one whose rows came
    /// from an editor's buffer before this was recorded. A caller with `None` has learned nothing
    /// and has to read the file, which is what it did for every file before this existed.
    pub fn words(&self) -> Option<&crate::words::WordSet> {
        self.words.as_ref()
    }

    pub fn origin(&self) -> SourceOrigin {
        self.origin
    }

    pub fn stamp(&self) -> FileStamp {
        self.stamp
    }

    pub fn fingerprint(&self) -> Option<FileFingerprint> {
        self.fingerprint
    }

    /// The file's location on disk.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn scope(&self) -> &FileScope {
        &self.scope
    }

    pub fn classes(&self) -> &[ClassSkeleton] {
        &self.classes
    }

    pub fn functions(&self) -> &[FunctionRow] {
        &self.functions
    }

    /// Whether calls written in this file are checked under `strict_types=1`.
    pub fn strict_types(&self) -> bool {
        self.strict_types
    }

    /// The signature of the function a declared symbol refers to.
    ///
    /// Keyed by symbol index because that is what the catalog hands out; a file declares few
    /// functions, so a scan beats a second map from the same key.
    pub fn function_of(&self, symbol: u32) -> Option<&FunctionRow> {
        self.functions
            .iter()
            .find(|function| function.symbol() == symbol)
    }
}

/// One declared class, with everything the semantic layer needs to flatten it.
#[derive(Debug)]
pub struct ClassSkeleton {
    pub(crate) fqn: Name,
    pub(crate) kind: ClassKind,
    pub(crate) is_abstract: bool,
    /// `enum Suit: string` -- the backing type, and `None` for a pure enum or anything else.
    pub(crate) enum_backing: Option<phrost_ty::TypeId>,
    pub(crate) is_final: bool,
    pub(crate) is_readonly: bool,
    /// Whether the declaration carries `#[Attribute]`. See [`FileHir`]'s `ClassModifiers`.
    pub(crate) is_attribute: bool,
    /// Whether `@deprecated` or `#[\Deprecated]` says the class should not be reached for.
    pub(crate) is_deprecated: bool,
    pub(crate) extends: Vec<ClassRef>,
    pub(crate) implements: Vec<ClassRef>,
    pub(crate) uses: Vec<ClassRef>,
    pub(crate) adaptations: Vec<TraitAdaptation>,
    pub(crate) members: Vec<MemberRow>,
    pub(crate) templates: Vec<TemplateRow>,
    /// `@extends Bar<Baz>` and its siblings, each kept as the whole type the tag wrote.
    ///
    /// The type carries both halves already: its base names the supertype, resolved like any other
    /// class reference, and its arguments are what this declaration supplied. Storing it whole means
    /// no second kind of row and no second resolution.
    ///
    /// A boxed slice rather than a `Vec`, because it is empty for all but a handful of classes in a
    /// project and an empty box costs no allocation.
    pub(crate) supertype_arguments: Box<[phrost_ty::TypeId]>,
    /// `@mixin Other` -- classes whose members are reachable through this one.
    ///
    /// Resolved to references like any supertype, because that is what they are for member lookup:
    /// the tag is the only thing in the source that says so, and goto on an inherited member has to
    /// land in the class that declared it.
    ///
    /// Followed in the same box by `@phpstan-sealed A|B` / `@psalm-inheritors A|B` -- the only
    /// classes allowed to extend or implement this one -- from [`Self::mixin_count`] on. One box for
    /// both because both are empty for nearly every class, and a second box was sixteen bytes on
    /// every row: 0.5 MB of a real checkout's 6.5 MB of classes, for six declarations that write
    /// the tag. The count fits in the padding the flags leave.
    pub(crate) related: Box<[ClassRef]>,
    pub(crate) mixin_count: u16,
}

/// A call whose string argument names a key a sibling method writes into an array it builds.
///
/// Drupal's `$form_state->getValue('email')` beside the `$form['email'] = [...]` its form's
/// `buildForm()` wrote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BuiltKey {
    /// The class or interface declaring the reading call.
    pub class: Box<str>,
    /// The reading call, whose first argument is the key.
    pub method: Box<str>,
    /// What a property key begins with; an array holding one is an element.
    pub property: Box<str>,
    /// The property whose literal value says what an element is.
    pub described_by: Box<str>,
    /// The property filing an element's value under a path whose first entry is its key.
    pub filed_under: Box<str>,
}

/// Where a framework keeps the tests of one of its packages.
///
/// Drupal's `Drupal\node\` in `node/src` has its unit tests in `node/tests/src/Unit`, under
/// `Drupal\Tests\node\Unit\`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TestLayout {
    /// The namespace prefix in front of a package's own segment.
    pub under: Box<str>,
    /// The segment written between that prefix and the package for its tests.
    pub infix: Box<str>,
    /// The kind of test: a segment of the namespace and a directory under [`Self::tests_dir`].
    pub suite: Box<str>,
    /// The directory a package's code is in.
    pub source_dir: Box<str>,
    /// The directory its tests are in, beside [`Self::source_dir`].
    pub tests_dir: Box<str>,
    /// The class such a test extends.
    pub base: Box<str>,
}

/// A call on a test double whose string argument names a method of what the double stands in for.
///
/// PHPUnit configures a mock's subject by name -- `$repo->method('find')`, or
/// `$repo->expects($this->once())->method('find')` one call along -- and the double's own type says
/// what the subject is: `createMock(Repo::class)` is a `MockObject&Repo`. So the string is a method
/// of the very value the call is made on, looked up as `->find()` would be.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StandInMethod {
    /// What makes a value a double: a type one of its operands descends from.
    pub stand_in: Box<str>,
    /// The configuring call.
    pub method: Box<str>,
    /// Which argument names the method.
    pub at: u16,
    /// Calls between the double and the configuring one that hand back a builder for it.
    pub through: Box<[Box<str>]>,
}

/// One `@template T of Bound`, resolved.
///
/// The bound rather than any argument: substituting an argument down a chain of `@extends` is a
/// separate job, and a bound is what the declaration promises about every argument it could take --
/// so reading it offers fewer members than the real type has and never more.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TemplateRow {
    pub name: Name,
    pub bound: Option<phrost_ty::TypeId>,
}

impl ClassSkeleton {
    /// Rebuilds one from a cache. The fields are private, and the codec is a sibling module.
    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per stored field, by design"
    )]
    pub(crate) fn from_parts(
        fqn: Name,
        kind: ClassKind,
        is_abstract: bool,
        enum_backing: Option<phrost_ty::TypeId>,
        is_final: bool,
        is_readonly: bool,
        is_attribute: bool,
        is_deprecated: bool,
        extends: Vec<ClassRef>,
        implements: Vec<ClassRef>,
        uses: Vec<ClassRef>,
        adaptations: Vec<TraitAdaptation>,
        members: Vec<MemberRow>,
        templates: Vec<TemplateRow>,
        supertype_arguments: Box<[phrost_ty::TypeId]>,
        mixins: Box<[ClassRef]>,
        inheritors: Box<[ClassRef]>,
    ) -> Self {
        let (related, mixin_count) = Self::relate(mixins, inheritors);
        Self {
            fqn,
            kind,
            is_abstract,
            enum_backing,
            is_final,
            is_readonly,
            is_attribute,
            is_deprecated,
            extends,
            implements,
            uses,
            adaptations,
            members,
            templates,
            supertype_arguments,
            related,
            mixin_count,
        }
    }

    /// The two lists in one box, and where the second starts. A class writing more than
    /// `u16::MAX` mixins keeps the first that many, which no declaration comes near.
    pub(crate) fn relate(
        mixins: Box<[ClassRef]>,
        inheritors: Box<[ClassRef]>,
    ) -> (Box<[ClassRef]>, u16) {
        if inheritors.is_empty() {
            let mut mixins = mixins.into_vec();
            mixins.truncate(usize::from(u16::MAX));
            let count = u16::try_from(mixins.len()).unwrap_or(u16::MAX);
            return (mixins.into_boxed_slice(), count);
        }
        let mut related = mixins.into_vec();
        related.truncate(usize::from(u16::MAX));
        let count = u16::try_from(related.len()).unwrap_or(u16::MAX);
        related.extend(inheritors);
        (related.into_boxed_slice(), count)
    }

    /// The `@template` parameters this class-like declares, in the order written.
    pub fn templates(&self) -> &[TemplateRow] {
        &self.templates
    }

    pub fn supertype_arguments(&self) -> &[phrost_ty::TypeId] {
        &self.supertype_arguments
    }

    pub fn mixins(&self) -> &[ClassRef] {
        &self.related[..usize::from(self.mixin_count)]
    }

    /// The classes its docblock allows to extend or implement it; empty where it allows any.
    pub fn inheritors(&self) -> &[ClassRef] {
        &self.related[usize::from(self.mixin_count)..]
    }

    /// Whether the declaration is `abstract`, and so allowed to leave a requirement unmet.
    pub fn is_abstract(&self) -> bool {
        self.is_abstract
    }

    pub(crate) fn enum_backing(&self) -> Option<phrost_ty::TypeId> {
        self.enum_backing
    }

    /// Whether this is an enum with a backing type, `enum Suit: string`.
    pub fn is_backed_enum(&self) -> bool {
        self.enum_backing.is_some()
    }

    pub fn is_final(&self) -> bool {
        self.is_final
    }

    pub fn is_readonly(&self) -> bool {
        self.is_readonly
    }

    /// Whether the declaration carries `#[Attribute]`, which is what makes a class usable as one.
    pub fn is_attribute(&self) -> bool {
        self.is_attribute
    }

    /// Whether the declaration says it is deprecated, by either spelling.
    pub fn is_deprecated(&self) -> bool {
        self.is_deprecated
    }

    /// The `use` clause's `insteadof` and `as` lines, resolved.
    pub fn adaptations(&self) -> &[TraitAdaptation] {
        &self.adaptations
    }

    pub fn fqn(&self) -> &Name {
        &self.fqn
    }

    pub fn kind(&self) -> ClassKind {
        self.kind
    }

    /// Declaration modifiers, in the order PHP writes them.
    ///
    /// Returned as written rather than as booleans a caller has to reassemble: everything that
    /// wants them wants them for display.
    pub fn modifier_words(&self) -> Vec<&'static str> {
        [
            (self.is_abstract, "abstract"),
            (self.is_final, "final"),
            (self.is_readonly, "readonly"),
        ]
        .into_iter()
        .filter_map(|(present, word)| present.then_some(word))
        .collect()
    }

    /// Whether this class directly names `fqn` as a supertype or a trait.
    ///
    /// Direct only, and the resolved name: `extends Repo` after `use App\Repo;` names `App\Repo`,
    /// and a `Repo` two namespaces over is a different class.
    pub fn inherits_from(&self, fqn: &str) -> bool {
        [&self.extends, &self.implements, &self.uses]
            .into_iter()
            .flatten()
            .any(|named| named.fqn.as_str().eq_ignore_ascii_case(fqn))
    }

    pub fn extends(&self) -> &[ClassRef] {
        &self.extends
    }

    pub fn implements(&self) -> &[ClassRef] {
        &self.implements
    }

    pub fn uses(&self) -> &[ClassRef] {
        &self.uses
    }

    pub fn members(&self) -> &[MemberRow] {
        &self.members
    }
}
