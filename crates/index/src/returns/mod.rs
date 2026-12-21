//! What a member returns, where the declaration is wrong about it.
//!
//! Mostly project-level configuration: installed once, by whoever knows which frameworks are
//! present, and unchanged when a file changes. That is why it lives beside the skeleton's own tables
//! instead of inside a file's -- and why
//! [`ProjectSkeleton::adopt`](crate::ProjectSkeleton::adopt) exists to carry it across an index
//! reload.
//!
//! One table is not configuration. A catalog key can be *declared*, by an attribute on a class --
//! `#[ContentEntityType(id: 'node')]` is what makes `getStorage('node')` mean `Node` -- and that
//! comes and goes with the file. Those are kept apart, with the file that claimed each one, so
//! re-ingesting a file withdraws exactly what it had said.
//!
//! Nothing here names a framework. The facts arrive as strings from above.

use phrost_hir::AttributeArgument;
use phrost_model::{BuiltinTy, FileId, TextRange};
use rustc_hash::FxHashMap;

mod annotations;
mod bindings;
mod branches;
mod catalogs;
mod container;
mod dispatch;
mod documentation;
pub(crate) mod fingerprint;
mod ini;
mod keys;
mod language;
mod mixins;
mod properties;
mod tables;
#[cfg(test)]
mod tests;

use self::catalogs::{CatalogValue, Claim};
pub use self::{
    catalogs::{NEAR_MISS_EDITS, NEAR_MISS_FLOOR, Place, edits_within},
    container::{ContainerFactoryRule, ContainerReachRule, DefinitionFileRule},
    documentation::{DocumentedByRule, DocumentedKey, DocumentedKeysRule, UserFacingDocblockRule},
};

/// Declarations whose stated sentinel never arrives.
///
/// Keyed by method name first because that is the lookup that fails: every member access in a
/// project asks, and all but a handful ask about a name nothing has a contract for. One hash of a
/// short string, and the hierarchy walk only happens for the names that matched.
#[derive(Debug, Default)]
pub struct ReturnContracts {
    /// Method name -> the classes that declare the contract for it.
    ///
    /// A list rather than one class, because two unrelated hierarchies can declare a contract for
    /// the same method name and the receiver decides which applies.
    unproduced: Vec<(Box<str>, Vec<Unproduced>)>,
    /// Method name -> methods whose first argument names the class they return.
    ///
    /// A `Vec` scanned rather than a map, and this one is measured: PHP compares method names without
    /// regard to case, so a hashed lookup has to fold the name first, and folding allocates on a path
    /// that every member access in a file walks. A framework contributes a handful of these, so the
    /// scan compares a handful of short strings and allocates nothing.
    from_argument: Vec<(Box<str>, Vec<ArgumentBinding>)>,
    /// Function name -> which argument names the class it returns, and in which catalog. The free
    /// function's half of [`Self::from_argument`], scanned for the same reason.
    from_function_argument: Vec<(Box<str>, FunctionArgument)>,
    /// Properties read through the method of the same name. A framework contributes one or two.
    method_properties: Vec<MethodProperty>,
    /// Properties read through the accessor their name spells. Same size, same reason.
    accessors: Vec<AccessorRule>,
    /// Methods `__call` answers for every name with a prefix. Same size, same reason.
    fluent_prefixes: Vec<FluentPrefixRule>,
    /// Catalog -> what a literal it does not list holds, and the text that puts a key outside it.
    unlisted: Vec<(Box<str>, phrost_model::BuiltinTy, Box<str>)>,
    /// Functions that render a template by name: which argument names it, which holds its
    /// variables, and whether the template also has every variable where the call is. A framework
    /// contributes one or two.
    rendered: Vec<(Box<str>, u16, u16, bool)>,
    /// Arrays that render the template they name -- Drupal's `#theme` -- and how they hand it
    /// variables.
    render_arrays: Vec<crate::renders::RenderArrayRule>,
    /// Calls handing every template a variable.
    shared_template_data: Vec<SharedTemplateRule>,
    /// Calls a template reader writes a component tag as: the function, and the prefix the name
    /// takes as a template's.
    component_calls: Vec<(Box<str>, Box<str>)>,
    /// Classes whose instance renders their own template: the class they descend from, the
    /// namespace they are declared under and the template name it spells.
    rendering_classes: Vec<(Box<str>, Box<str>, Box<str>)>,
    /// Calls naming the class a callee's bound closures run as. See `crate::ConfiguredThisRule`.
    configured_this: Vec<crate::ConfiguredThisRule>,
    /// Inputs a class declares in a property's string. See `crate::DeclaredInputsRule`.
    declared_inputs: Vec<crate::DeclaredInputsRule>,
    /// How a framework's migrations write a table -- see [`crate::schema`].
    written_schema: Vec<crate::schema::WrittenSchemaRule>,
    /// Static methods handing back the class named after their caller. See [`NamedAfterRule`].
    named_after: Vec<NamedAfterRule>,
    /// Templates a subclass fills by its own name. See [`NamedArgumentRule`].
    named_arguments: Vec<NamedArgumentRule>,
    /// Method name -> the fixed catalog key whose class it returns. See [`KeyedReturnRule`].
    keyed_returns: Vec<(Box<str>, Vec<KeyedReturnRule>)>,
    /// Bare generic returns a framework fills, by method name.
    filled_returns: Vec<(Box<str>, Vec<FilledReturnRule>)>,
    /// Static methods giving a class a method by name, and the trait whose users take them: see
    /// the seam's `MacroRegistrar`.
    macro_registrars: Vec<(Box<str>, Box<str>)>,
    /// Which names a class writes its stated properties under. See `crate::StatedPropertiesRule`.
    stated: Vec<crate::StatedPropertiesRule>,
    /// Methods called without the prefix they are declared under. Same size, same reason.
    prefixed_methods: Vec<PrefixedMethodRule>,
    /// Method name -> what it hands the callback it is given. Same shape and same reason as the
    /// one above; a framework contributes a handful.
    invokes_callback: Vec<(Box<str>, Vec<InvokedCallbackRow>)>,
    /// Method name -> the unions an earlier call on the same receiver settles. Same shape and same
    /// reason as the two above: a handful of short names, scanned rather than folded and hashed.
    chained: Vec<(Box<str>, Vec<ChainedBranch>)>,
    /// Method name -> the collection-or-element unions an earlier call settles. Same shape, same
    /// reason. See [`ChainedOperandRule`].
    chained_operands: Vec<(Box<str>, Vec<ChainedOperandRule>)>,
    /// Method name -> the unions the call's own shape settles, by leaving an argument out.
    ///
    /// Kept apart from [`Self::chained`] rather than folded into it: the branches of one are builtins
    /// and of the other are classes, and the two are asked at different moments -- the chain contract
    /// needs the steps before the call, this one needs only how many arguments the call wrote.
    defaulted: Vec<(Box<str>, Vec<DefaultBranch>)>,
    /// Method name -> methods whose return class one of the call's own arguments names.
    ///
    /// The claim a `@return T` bound to a `class-string<T>` parameter makes, for a declaration that
    /// does not make it. Kept apart from [`Self::from_argument`] because the two read different
    /// things: that one indexes a catalog with a string, and this one has nothing to look up -- the
    /// string *is* the class. Same shape and same reason as its neighbours: a handful of short
    /// names, scanned rather than folded and hashed.
    argument_class: Vec<(Box<str>, Vec<ArgumentClass>)>,
    /// How a docblock can say its documentation is written on another declaration.
    ///
    /// A framework's own coding standard, contributed as strings for the reason everything else here
    /// is: nothing in this crate names a framework.
    documented_elsewhere: Vec<DocumentedByRule>,
    /// Declarations whose docblock a framework shows to a person, by the shape of the name.
    ///
    /// A `Vec` scanned rather than a map, and a framework contributes two: the question is asked
    /// once per declaration by a rule a project has to switch on, against a handful of short
    /// infixes, and the commonest answer is that the list is empty.
    user_facing_docblocks: Vec<UserFacingDocblockRule>,
    /// What the framework's container builds and which static calls reach into it.
    container: container::ContainerRules,
    /// Method name -> the extension points a call to it declares by the name it is handed.
    ///
    /// Keyed by method name, and scanned rather than hashed, for the reason [`Self::from_argument`]
    /// records: a framework contributes a handful of these and nearly every call in a project asks
    /// about a name none of them has.
    dispatchers: Vec<(Box<str>, Vec<DispatchRule>)>,
    /// Catalog -> the name a call dispatched -> every call that dispatches it.
    ///
    /// Beside [`Self::declared`] rather than inside it, and the difference is what a key *names*: a
    /// declared key names a class the index holds, and this one names a place in a body. A dispatch
    /// has no declaration at all -- that is the whole reason it is worth indexing -- so there is
    /// nothing for [`Self::catalog_class`] to answer and nothing that could travel as a [`Claim`].
    ///
    /// Kept out of [`Self::catalog_holds`] on purpose. A dispatch is only a dispatch once its
    /// receiver has been checked against the rule's class, and this crate holds no hierarchy, so the
    /// membership question cannot be answered here. Whoever can walk the hierarchy asks for the
    /// calls and decides.
    dispatched: FxHashMap<Box<str>, FxHashMap<Box<str>, Vec<Dispatch>>>,
    /// Method name -> methods whose key was passed to the call that produced the receiver.
    ///
    /// Kept apart from [`Self::from_argument`] rather than folded into it with an optional field: the
    /// two are asked in different places -- one has a literal to hand, the other has to look back a
    /// step -- and a shared row would make every member access pay for the lookback.
    through_argument: Vec<(Box<str>, Vec<ForwardedBinding>)>,
    /// Method name -> the catalogs a literal first argument to it is a key of.
    ///
    /// The same rules as [`Self::through_argument`], keyed by the call that *writes* the key rather
    /// than by the one that reads it. Two indexes over one set of rules because the two questions
    /// arrive from opposite ends: resolving `$storage->load($id)` has the reading method in hand and
    /// looks back for the call that produced the receiver, while reporting a key that no catalog
    /// holds has the writing call in hand and never needs to know what was done with the result.
    /// Deriving either from the other at the point of use would mean scanning every rule there is,
    /// once per call site in the file.
    keyed_by_call: Vec<(Box<str>, Vec<ForwardedKey>)>,
    /// Catalog name -> what its keys name.
    ///
    /// A set of named tables rather than one table per concept, so nothing here has to know what a
    /// service or an entity type is. A framework picks the names and fills them; this stores them.
    catalogs: FxHashMap<Box<str>, FxHashMap<Box<str>, CatalogValue>>,
    /// The keys of each catalog the project's own files declare, as against its dependencies'.
    ///
    /// Read by nothing but the order a list of keys is offered in: 1 876 service ids on one real
    /// project, and the two hundred a person is writing against are theirs. A set beside the tables
    /// rather than a bit inside them, because it is as large as the project's own code and no
    /// larger, and every other reader of a key would have to step over the bit.
    own_keys: FxHashMap<Box<str>, rustc_hash::FxHashSet<Box<str>>>,
    /// The same, for keys a declaration claimed rather than configuration named.
    ///
    /// Claimants rather than an answer, because two declarations claiming one key have no answer
    /// between them -- see [`Self::catalog_class`].
    declared: FxHashMap<Box<str>, FxHashMap<Box<str>, Vec<Claim>>>,
    /// Properties a class answers through `__get`, and what reading one gives back.
    ///
    /// One flat list rather than a map keyed by name, because half of these are not keyed by a name
    /// at all -- a catalog rule speaks for every key the project registered -- and because a
    /// framework contributes a handful. A scan of a handful of short strings costs less than folding
    /// a name to hash it, which is the same measurement [`Self::from_argument`] records.
    magic_properties: Vec<PropertyBinding>,
    /// `@mixin` tags a framework's classes behave as though they wrote, by the class's folded name:
    /// the mixins as a written one would be stored, and the parameterised ones' types beside them
    /// for the generics reader -- the same two halves a written `@mixin Builder<static>` lands in.
    implied_mixins: FxHashMap<Box<str>, (Vec<phrost_sema::ClassRef>, Vec<phrost_ty::TypeId>)>,
    /// Methods a class's `__call` hands back to their own declarations, by the class's folded name.
    opened_methods: FxHashMap<Box<str>, Vec<Box<str>>>,
    /// Methods whose `return X::class;` makes `X` a mixin of the class declaring them.
    mixin_methods: Vec<Box<str>>,
    /// Classes each class's `@method` tags were generated from, by the class's folded name.
    tag_sources: FxHashMap<Box<str>, Vec<phrost_sema::ClassRef>>,
    /// The reads whose type is a table lookup, and the tables. Two lists because the rules are a
    /// handful compiled into the binary and the tables are hundreds read out of the checkout.
    tabled: Vec<TabledBinding>,
    tables: FxHashMap<Box<str>, FxHashMap<Box<str>, PropertyRows>>,
    /// What kind of thing each key is, which is how a table is found: the tables are keyed by
    /// kind, because four hundred keys on a real checkout share thirty of them.
    kinds: FxHashMap<Box<str>, FxHashMap<Box<str>, Box<str>>>,
    /// The declarations whose own body states a table. A handful, compiled into the binary.
    declared_tables: Vec<crate::tables::DeclaredTableRule>,
    /// Which attribute argument is a key in which catalog.
    attribute_keys: Vec<AttributeKeyRule>,
    derived_keys: Vec<DerivedKeyRule>,
    derived_names: Vec<DerivedNameRule>,
    /// Array key -> the catalogs the value written under it indexes.
    ///
    /// The shape a call cannot express, because there is no call: `['#type' => 'textfield']` names a
    /// registered element and nothing about it is a method, an argument or a receiver. Compared
    /// exactly and not folded, unlike every method name beside it -- PHP array keys are
    /// case-sensitive, and `'#Type'` is a different slot that means nothing.
    array_keys: Vec<(Box<str>, Vec<Box<str>>)>,
    /// Which array key names the class that documents the array's other keys. See
    /// [`DocumentedKeysRule`].
    documented_keys: Vec<DocumentedKeysRule>,
    /// The namespace segment a framework's attribute classes sit in, and the annotations that
    /// stand for a plain object rather than for an attribute.
    ///
    /// Read only by the offer to convert an annotation into an attribute, which is why they are a
    /// list of four short strings rather than a map: nothing on a request path asks.
    attributes_in: Option<Box<str>>,
    annotation_values: Vec<(Box<str>, Box<str>)>,
    /// What a scalar in a configuration file names. Read only by the feature that answers a request
    /// in one, so a list scanned in order rather than an index.
    config_references: Vec<crate::configuration::ConfigReference>,
    /// How the project's Twig loader names templates, one per framework rendering Twig.
    twig_loaders: Vec<crate::configuration::TwigLoader>,
    /// Templates whose variables are another's, as a project stated it: `(templates, from)`.
    twig_contexts: Vec<(Box<str>, Box<str>)>,
    /// Templates classes keep in a property, as a project stated them.
    twig_inlines: Vec<crate::renders::TwigInline>,
    /// Classes whose construction in a kept method declares a key, with the catalog it is of.
    constructed_entries: Vec<(Box<str>, Box<str>)>,
    /// The methods those constructions are read from.
    construction_methods: Vec<Box<str>>,
    /// The catalogs holding a Twig template's filters, functions and tests.
    twig_callables: Option<[Box<str>; 3]>,
    /// File-name suffixes whose mapping keys are class names -- see `yaml_class_keys`.
    class_keyed_files: Vec<Box<str>>,
    /// Catalogs that hold every key there is.
    ///
    /// The difference between "this id is not registered" and "this id is not one I can see", which
    /// is the difference between a report and silence. Only whoever fills a catalog knows which it
    /// is: Drupal's container is loaded from a list of files this reads in full, so an id missing
    /// from it does not exist -- while a route can be generated at runtime from an entity type's
    /// link templates and a permission from a callback, so a missing one may still be real.
    closed: Vec<Box<str>>,
}

/// A call handing every template a variable: `class::method($name, $value)`, and `helper()->method(
/// $name, $value)` where a function called with nothing hands back the instance.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SharedTemplateRule {
    pub class: Box<str>,
    pub method: Box<str>,
    pub helper: Option<Box<str>>,
}

/// A method that dispatches an extension point by the name it is handed.
///
/// The framework's own rule, restated in this crate's terms like every other one here. What makes
/// it different from every neighbour is the direction: the others read a name a call wrote and say
/// what it *means*, and this one says the name **exists** -- there is no declaration of it anywhere,
/// so the call is the only thing in the project that says so.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DispatchRule {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// Which argument holds the name, counted from zero.
    pub argument: u16,
    /// Whether that argument may be a list of names rather than one.
    pub several: bool,
    /// What the declaration the name implies is called before the part the call writes, and after
    /// it. `alter('x')` runs `hook_x_alter`; `invokeAll('x')` runs `hook_x`.
    pub names: Box<str>,
    pub suffix: Box<str>,
    pub catalog: Box<str>,
}

/// One call that dispatches one name.
///
/// Carries the receiver rather than a verdict about it, because the verdict needs a hierarchy and
/// this crate holds none. The gate is real and it is applied by whoever reads this -- see
/// [`ReturnContracts::dispatched`] for why it cannot be applied here, and [`Self::required`] for
/// what it is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Dispatch {
    pub file: FileId,
    /// The declaration name the call implies: the convention's prefix, what the call wrote, and the
    /// method's own suffix. `alter('x')` runs `hook_x_alter`.
    ///
    /// Interned, and the reason is that a reader hands it back as the name of the thing it found --
    /// which is a `Name` everywhere else in the project, because nothing above this layer should
    /// have to care that this one was pasted together rather than parsed.
    pub name: phrost_model::Name,
    /// The whole call, for a reader that wants to show what it passes.
    pub range: TextRange,
    /// Where the name itself is written: what a jump selects.
    ///
    /// A range and not the text, because nothing here keeps a closed file's text -- the same reason
    /// every declaration's `name_range` is a range. It survives compaction and a cache restore,
    /// which a snapshot of the source would not.
    pub name_range: TextRange,
    /// The dispatching method, as the call wrote it.
    pub method: Box<str>,
    /// The class the receiver has to be, or descend from, for this call to dispatch anything.
    pub required: Box<str>,
    /// What the call was written on, when the file itself settles it.
    ///
    /// `None` for a receiver this could not identify -- a bare local, a chain of two steps. Such a
    /// call is evidence that *something* dispatches the name and no evidence about *what*, and the
    /// two readers of this table want opposite things from that: one asks where a name comes from
    /// and must not answer, the other asks whether a name exists at all and must not report. Both
    /// are the safe direction of the same missing fact, which is why the row is kept rather than
    /// dropped.
    pub receiver: Option<DispatchReceiver>,
}

/// The class a dispatching call's receiver was read off, and the member read on it.
///
/// `$this->moduleHandler` is the enclosing class and `moduleHandler`; `\Drupal::moduleHandler()` is
/// `Drupal` and the same name.
///
/// A member of a named class rather than a resolved type, because resolving one at ingest would mean
/// asking the index about a file that may not be in it yet -- and then which answer a file got would
/// depend on the order files were discovered, which is the one thing the index is checked against.
/// Both halves are settled by the dispatching file alone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DispatchReceiver {
    pub owner: Box<str>,
    pub member: Box<str>,
}

/// An attribute argument a framework says is a catalog key.
///
/// The class carrying the attribute is what the key names, so there is nothing else to record.
#[derive(Clone, PartialEq, Eq, Debug)]
struct AttributeKeyRule {
    /// The attribute's name. Matched against the last segment of the one written, which is how an
    /// attribute is written -- resolving it properly would mean running the def-map over every
    /// attribute in the project during ingest.
    attribute: Box<str>,
    argument: RuleArgument,
    catalog: Box<str>,
}

/// A catalog key a framework says a declaration spells out of two of its own arguments.
///
/// This crate's own spelling of `phrost_framework`'s rule, for the reason every contract here has
/// one: it arrives as strings from above and nothing in it may depend on how a file was parsed.
#[derive(Clone, PartialEq, Eq, Debug)]
struct DerivedKeyRule {
    attribute: Box<str>,
    /// The argument whose array entries each derive one key.
    keys_of: RuleArgument,
    /// The argument whose value every derived key is named after.
    named_after: RuleArgument,
    /// The spelling, with `{name}` and `{key}` filled in.
    spelling: Box<str>,
    /// Rewrites applied to `{key}`, in order.
    rewrite: Vec<(Box<str>, Box<str>)>,
    catalog: Box<str>,
}

impl DerivedKeyRule {
    /// The key this rule spells for one entity id and one entry key.
    fn spell(&self, name: &str, key: &str) -> Box<str> {
        let mut key = key.to_owned();
        for (from, to) in &self.rewrite {
            if key.contains(&**from) {
                key = key.replace(&**from, to);
            }
        }
        self.spelling
            .replace("{name}", name)
            .replace("{key}", &key)
            .into()
    }
}

/// A catalog key a framework says is carried in a declaration's own name.
#[derive(Clone, PartialEq, Eq, Debug)]
struct DerivedNameRule {
    /// The catalog whose keys are the prefixes a name may begin with.
    prefixed_by: Box<str>,
    /// A literal prefix that counts too, separator included. Empty for none.
    or_prefix: Box<str>,
    catalog: Box<str>,
}

/// Which argument of an attribute a rule speaks for.
///
/// This crate's own spelling of the same two cases the lowered literal carries, for the reason
/// everything else here has one: a contract arrives as strings from above and nothing in it may
/// depend on how a file was parsed.
#[derive(Clone, PartialEq, Eq, Debug)]
enum RuleArgument {
    /// `id:`, compared the way PHP compares an argument name.
    Named(Box<str>),
    /// Counted from zero, for an attribute whose id the call writes without naming it.
    At(u16),
}

impl RuleArgument {
    /// Whether a literal written at `slot` is the argument this rule names.
    fn matches(&self, slot: &AttributeArgument) -> bool {
        match (self, slot) {
            (Self::Named(wanted), AttributeArgument::Named(written)) => {
                wanted.eq_ignore_ascii_case(written.as_str())
            }
            (Self::At(wanted), AttributeArgument::At(written)) => wanted == written,
            _ => false,
        }
    }
}

/// A method whose first argument decides what it returns.
///
/// `\Drupal::service('application.manager')` returns whatever that id was registered as, and the
/// declaration can only say `mixed`. The binding says which table the argument indexes; the table
/// says what the answer is.
///
/// Which argument is the key is part of the rule, because it is the callee's business: nearly every
/// method that looks a value up by a string puts the string first, and
/// `AccessResult::allowedIfHasPermission($account, $permission)` does not. The body layer keeps every
/// literal a call wrote along with its position -- see `PathStep::MethodReturn` -- so this is a fact
/// What one method hands the callback it is given.
///
/// The stored form of the framework seam's `InvokedCallback`, keyed by method name the way every other
/// contract here is. `parameters` keeps its holes: a position the framework does not name is a
/// `None` that holds its place, because `extend`'s container is second and dropping the unnamed
/// service before it would move the container onto the service.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InvokedCallbackRow {
    /// Fully qualified, without a leading separator. Anything below it is covered.
    pub class: Box<str>,
    /// Which of the callee's parameters the callback fills. See
    /// the seam's `InvokedCallback::argument` for why it is a parameter and not a position.
    pub argument: usize,
    /// What the callback's parameters receive, in written order.
    pub parameters: Box<[Option<Box<str>>]>,
}

/// to state rather than one to work around.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArgumentBinding {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// Which argument is the key, counted from zero.
    pub at: u16,
    /// What the method appends to the argument before looking the key up. Empty for none.
    ///
    /// The framework's own field, restated here for the reason `AttributeArgument` is: the store is
    /// below the seam. See `phrost_framework`'s `ArgumentBinding::suffix` for why the method rather
    /// than the framework decides it.
    pub suffix: Box<str>,
    /// Which catalog the argument is a key into.
    pub catalog: Box<str>,
    /// Whether the method asks if the key is there rather than reading it: `hasService($id)`. What
    /// it returns is then nothing the key names, and the key it writes may be one nothing registers.
    pub asks: bool,
}

/// A property read through the method of the same name. The seam's `MethodBackedProperty`, restated
/// below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MethodProperty {
    pub class: Box<str>,
    pub returns: Box<str>,
    pub through: Box<str>,
    /// The suffix of the attribute counting it -- see the seam's `MethodBackedProperty`.
    pub counted: Option<Box<str>>,
    /// Relations read through a key in the model's row, and that key's suffix -- see the seam's
    /// `KeyedRelation`.
    pub keyed: Box<[(Box<str>, Box<str>)]>,
}

/// The framework seam's `NamedTemplateArgument`, restated below it -- see it for each field.
#[derive(Clone, Debug)]
pub struct NamedArgumentRule {
    pub class: Box<str>,
    pub template: Box<str>,
    pub from_property: Option<Box<str>>,
    pub unless: Vec<Box<str>>,
    pub app_directory: Box<str>,
    pub default_namespace: Box<str>,
    pub names: fn(&str, &str) -> Vec<String>,
}

/// The framework seam's `NamedAfterCaller`, restated below it -- see it for each field.
#[derive(Clone, Debug)]
pub struct NamedAfterRule {
    pub class: Box<str>,
    pub method: Box<str>,
    pub unless: Vec<Box<str>>,
    pub app_directory: Box<str>,
    pub default_namespace: Box<str>,
    pub name: fn(&str, &str) -> String,
}

/// A bare generic return the framework fills from the receiver. The seam's `FilledReturn`,
/// restated below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FilledReturnRule {
    pub class: Box<str>,
    pub arguments: Box<[FilledArgumentRule]>,
}

/// One argument of a [`FilledReturnRule`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FilledArgumentRule {
    Builtin(phrost_model::BuiltinTy),
    /// A template of [`FilledReturnRule::class`], by name.
    Template(Box<str>),
}

/// A method returning the class one fixed catalog key names. The seam's `KeyedReturn`, restated
/// below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeyedReturnRule {
    pub class: Box<str>,
    pub catalog: Box<str>,
    pub key: Box<str>,
    pub nullable: bool,
}

/// A property read through the accessor its name spells. The seam's `AccessorProperty`, restated
/// below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AccessorRule {
    pub class: Box<str>,
    pub prefix: Box<str>,
    pub suffix: Box<str>,
    pub attribute: Box<str>,
}

/// A method `__call` answers for every name with a prefix, with the receiver. The seam's
/// `FluentPrefix`, restated below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluentPrefixRule {
    pub class: Box<str>,
    pub prefix: Box<str>,
}

impl FluentPrefixRule {
    /// Whether `name` is one of the names this answers: the prefix, then an upper-case letter.
    pub fn spells(&self, name: &str) -> bool {
        name.len() > self.prefix.len()
            && name.is_char_boundary(self.prefix.len())
            && name[..self.prefix.len()].eq_ignore_ascii_case(&self.prefix)
            && name[self.prefix.len()..]
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
    }
}

/// A method called without the prefix it is declared under. The seam's `PrefixedMethod`, restated
/// below it for the reason [`FunctionArgument`] is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PrefixedMethodRule {
    pub class: Box<str>,
    pub prefix: Box<str>,
    pub builder: Box<str>,
    pub marked: bool,
}

/// Which argument of a free function is a key, and into which catalog.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FunctionArgument {
    pub at: u16,
    pub catalog: Box<str>,
}

/// How many of the catalog's class a forwarded method gives back.
///
/// The framework's own `Forwarded`, restated here because this crate cannot see that one -- the same
/// arrangement `AttributeArgument` has, and for the same reason: the store is below the seam and the
/// mapping happens where both are visible.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Forwarded {
    /// One of it, keeping whatever the declaration said about null.
    Instance,
    /// An array of it.
    ManyOf,
}

/// A method whose return class was decided one call earlier.
///
/// `$storage->load($id)` after `getStorage('node')`: nothing at the `load` call names the entity,
/// and the receiver's class cannot either, because one storage class serves many entity types.
///
/// Only the class is taken from the catalog. Whether the result can be null, and whether there is
/// one of it, stay whatever the declaration said -- an id matching no row really does return null.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ForwardedBinding {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// The method that produced the receiver, whose first argument is the key.
    pub through: Box<str>,
    /// Which catalog that key is a key into.
    pub catalog: Box<str>,
    /// Whether the method gives back one of the catalog's class or an array of them.
    pub yields: Forwarded,
}

/// A call whose literal first argument is a key, read by a method one call later.
///
/// What [`ForwardedBinding`] says, read from the other end: the id in `getStorage('node')` is a key
/// whether or not anything is ever loaded from the storage it returns, so a report on it needs no
/// second call to look at.
///
/// [`Self::returns`] is what keeps that honest. `getStorage` is a name a project may declare for
/// something else entirely, and a name alone would make every one of them a catalog key -- the
/// "sometimes a key" mistake a closed catalog turns into an error on correct code. The call has to
/// hand back the class whose methods forward the key, which is a fact its own signature states.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ForwardedKey {
    /// The class or interface the call must return for its argument to be a key. Anything below it
    /// counts, because an override inherits the contract along with the signature.
    pub returns: Box<str>,
    /// Which catalog that argument is a key into.
    pub catalog: Box<str>,
}

/// A property a class answers through `__get`, which no declaration writes.
///
/// The property counterpart of [`ArgumentBinding`]: that one reads a string a call was given, this
/// one reads the name the property was spelled with. Both say what comes back, and both are needed
/// because the same read has two spellings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PropertyBinding {
    /// The class or interface whose accessor answers. Anything below it is covered.
    pub class: Box<str>,
    /// Which property names this speaks for.
    pub name: PropertyNames,
    /// What reading one gives back, fully qualified.
    pub holds: Box<str>,
    /// Whether reading it can give null.
    pub nullable: bool,
}

/// A property whose type is looked up per name, in a table the project states.
///
/// The other half of [`PropertyBinding`], and the half it cannot be: that one holds one class for
/// every name its accessor answers to, and here every name holds something different. What settles
/// which table to read is a key written on an earlier link of the chain -- the same lookback
/// [`ForwardedKey`] uses.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TabledBinding {
    /// The class or interface whose accessor answers. Anything below it is covered.
    pub class: Box<str>,
    /// The method that produced the receiver. Its first argument is the key.
    pub through: Box<str>,
    /// Which catalog that key belongs to.
    pub catalog: Box<str>,
    /// The method handing back one entry per row, each holding every property. `None` for a class
    /// with no such method.
    pub rows: Option<Box<str>>,
}

/// One complete table, for the pass that interns the shape it describes.
///
/// A name because the tuple is three deep, and it is owned rather than borrowed because the caller
/// holds it across a mutable borrow of the type table -- see [`ReturnContracts::complete_tables`].
pub type CompleteTable = (Box<str>, Box<str>, Vec<(Box<str>, Option<BuiltinTy>)>);

/// What one catalog key's values are called and what each holds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PropertyRows {
    /// One entry per property, in the order the declaration writes them. `None` where nothing can
    /// be said about what is in it -- the property is still *there*, which is the fact a shape
    /// needs.
    pub properties: Vec<(Box<str>, Option<BuiltinTy>)>,
    /// Whether these are all of them. Only a complete table may become an `array{...}`: a shape
    /// claims that the names it lists are the names there are.
    pub complete: bool,
}

/// Which property names a [`PropertyBinding`] speaks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PropertyNames {
    /// One name, which the framework's own source writes.
    Exactly(Box<str>),
    /// Every key of a catalog, which the project's configuration fills.
    KeyOf(Box<str>),
}

/// One class's promise that a method never hands back a sentinel its declaration admits.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Unproduced {
    class: Box<str>,
    /// Which sentinel: `null` for a framework's non-null contract, `false` for a standard-library
    /// call whose failure branch a configuration decides.
    sentinel: BuiltinTy,
    /// The state the sentinel *is* produced in, for a contract that hides a real one.
    ///
    /// `None` where no run produces it at all, which is a proof and has nothing to disclose. Kept
    /// here rather than left in the provider because the message that discloses it is written three
    /// crates away, and a reason that lives only in a doc comment cannot be shown to anybody.
    only_when: Option<Box<str>>,
    /// The argument position whose presence the state needs, where the call can be read for it.
    ///
    /// `None` where the state is about the object rather than the call -- a file with no URI yet,
    /// a request stack nothing pushed to, a connection put in a silent error mode. Where it is
    /// `Some`, a call with no argument there is not in the state and has nothing to disclose.
    needs_argument: Option<u16>,
}

impl ReturnContracts {
    pub fn is_empty(&self) -> bool {
        self.unproduced.is_empty()
            && self.from_argument.is_empty()
            && self.from_function_argument.is_empty()
            && self.method_properties.is_empty()
            && self.prefixed_methods.is_empty()
            && self.through_argument.is_empty()
            && self.magic_properties.is_empty()
            && self.catalogs.is_empty()
            && self.declared.is_empty()
            && self.dispatched.is_empty()
    }
}

/// The list for `method`, added if it is not there yet.
fn entry<'a, T>(rows: &'a mut Vec<(Box<str>, Vec<T>)>, method: &str) -> &'a mut Vec<T> {
    let at = match rows
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case(method))
    {
        Some(at) => at,
        None => {
            rows.push((method.into(), Vec::new()));
            rows.len() - 1
        }
    };
    &mut rows[at].1
}

/// The list for `method`, compared the way PHP compares a method name.
fn find<'a, T>(rows: &'a [(Box<str>, Vec<T>)], method: &str) -> Option<&'a Vec<T>> {
    rows.iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(method))
        .map(|(_, values)| values)
}

/// One method's union, and the branch a call that left an argument out gets.
///
/// [`Self::then`] names a class, and it is only ever *one of the operands the declaration already
/// wrote*: the reader checks that before using it, so this can select a branch and never invent one.
/// Nothing here enforces it -- this crate holds no types and no hierarchy -- which is why the rule is
/// written down at both ends.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DefaultBranch {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// The argument whose absence decides, counted from zero. A call writing this many arguments or
    /// fewer has left it out.
    pub unless_given: u16,
    /// The branch that survives, fully qualified.
    pub then: Box<str>,
}

/// One method whose return class an argument to the call names.
///
/// Nothing here says which class: the answer is whatever the *caller* wrote, which is what makes the
/// rule unable to invent one. What it takes to be allowed to speak at all -- the declaration saying
/// nothing narrower than `object`, and the written name being a class the index holds -- is checked
/// by the reader, because this crate holds no types.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArgumentClass {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// Which argument names the class, counted from zero.
    pub argument: u16,
}

/// A union of a collection and its element, and the earlier calls that settle it. The framework's
/// `ChainedOperand`, restated below the seam.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChainedOperandRule {
    /// The class declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// Calls earlier in the chain that make it many whatever they are given.
    pub after: Vec<Box<str>>,
    /// Calls earlier in the chain that make it many when they are given a count.
    pub counted_by: Vec<Box<str>>,
    /// The operand that is the many.
    pub many: Box<str>,
}

/// One method's union, and the earlier call on the same receiver that settles it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChainedBranch {
    /// The class or interface declaring the method. Anything below it is covered.
    pub class: Box<str>,
    /// The call that switches the answer, earlier in the same chain.
    pub after: Box<str>,
    pub then: phrost_model::BuiltinTy,
    pub otherwise: phrost_model::BuiltinTy,
}
