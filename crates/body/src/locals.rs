//! What a local is bound to at a given offset, and which construct did the binding.
//!
//! A narrowing and an assignment can both apply to the same name, and whichever was written later
//! in the text wins over the other -- so this is the layer that ranks them, rather than reporting
//! either alone.

use phrost_hir::{
    ExprId, FileHir,
    body::{BindKind, ExprData, StmtData},
};
use phrost_model::{BuiltinTy, Name, TextSize};

use crate::{
    binding::{Bound, argument_bindings, bound_by, destructured_names, destructured_slot},
    facts::BodyFacts,
    narrowing::Subject,
    path::{Otherwise, PathRoot, PathStep, ValuePath, path_of},
    reach::Reach,
    scope::{Scope, ScopeKind},
    walk::{visit_catches, visit_foreach_bindings, visit_foreach_targets, visit_statements},
};

mod assignments;
mod declarations;
mod otherwise;

/// The interned name a local is written under.
///
/// A caller holding a string has no way to reach it otherwise: a skeleton interns declarations, and
/// a variable's name is interned by whatever lowered the file it is written in.
///
/// Whether or not anything binds it, which is the point. A guard can be the only claim about a name
/// -- `if (!$x instanceof T) { break; }` says what `$x` is for the rest of the loop even where
/// nothing ever assigned it -- so a search restricted to bound names would lose exactly the case
/// worth having.
///
/// Case-sensitively, as PHP compares variable names and unlike everything else it compares.
pub fn local_name(hir: &FileHir, offset: TextSize, written: &str) -> Option<Name> {
    if let Some(bound) = locals_in_scope(hir, offset)
        .into_iter()
        .find(|name| name.as_str() == written)
    {
        return Some(bound);
    }

    let mut found = None;
    Scope::visit_every_expression(hir, &mut |hir, expr| {
        if found.is_some() {
            return;
        }
        if let phrost_hir::body::ExprData::Variable { name, .. } = hir.expr(expr)
            && name.as_str() == written
        {
            found = Some(name.clone());
        }
    });
    found
}

/// The interned `Name` a literal array key was written under, anywhere in this file.
///
/// The element-key counterpart of [`local_name`], and it exists for the same reason: a reader that
/// has *text* and needs the `Name` a path is spelled with has nowhere to intern one, so it finds
/// the one lowering already made.
///
/// # Why the project's interner is the wrong place to look
///
/// An array key is **data**, not a declaration. `$constants['C']` says nothing about the project
/// having declared a `C`, so looking the key up among the project's names asks a question with no
/// bearing on the answer -- and gets `None` for every key no class or member happens to share a
/// spelling with. A key lives only inside a *body*, and a closed file's body is never lowered, so
/// the project's interner will not hold one however large the project is.
///
/// Measured before this existed: `$constants['C']->` lost its whole path in a running server --
/// and with it both the guard branch and the `@assert` branch that depend on having one -- while
/// `$constants['image']->` kept it, because `image` happened to be a method name somebody
/// declared. The in-process test harness held every fixture's bodies in the project's own
/// interner, so it answered correctly and hid the bug.
///
/// The first match by text, and duplicates cost nothing: every occurrence of one key in one file
/// interns to the same `Name`, so which one is found cannot change the answer.
pub fn element_key_name(hir: &FileHir, written: &str) -> Option<Name> {
    let mut found = None;
    Scope::visit_every_expression(hir, &mut |hir, expr| {
        if found.is_some() {
            return;
        }
        if let ExprData::Index { key: Some(key), .. } = hir.expr(expr)
            && key.as_str() == written
        {
            found = Some(key.clone());
        }
    });
    found
}

/// What binds a local, and what it holds.
///
/// The same search as [`local_value`], keeping which kind of binding won. Worth reporting because it
/// answers a different question for a reader than the type does: whether a name is an input, a local
/// that was assigned, or one a guard refined.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LocalBinding {
    pub value: ValuePath,
    pub kind: BindingKind,
    /// Where the value was written, when an expression wrote it.
    ///
    /// The names inside a value's path mean what they meant *there*, not what they mean at the
    /// position asking. `$one = $one->find()` is the case that forces it: reading the receiver at
    /// the asking position finds this same assignment and goes round again, while reading it where
    /// it is written finds the assignment above it.
    ///
    /// `None` for a binding that is a declaration rather than an expression -- a parameter or a
    /// `catch` -- whose value is a written type and holds no name to resolve. A `global` is the one
    /// declaration that carries a position, because what it imports was written somewhere else: at
    /// the file's own top level, where the names in its value mean what they mean there.
    pub written_at: Option<TextSize>,
}

/// One write to a name or a slot from a branch the position is not in.
#[derive(Clone)]
pub(crate) struct MaybeWrite<'f> {
    pub(crate) at: TextSize,
    pub(crate) expr: ExprId,
    /// The write as the body's facts hold it, which is what knows the branches it is in -- see
    /// [`crate::facts::BodyFacts::overwrites`].
    pub(crate) site: &'f crate::facts::WriteSite,
    /// Where the outermost branch it is in begins. See [`Scope::maybe_written`].
    pub(crate) since: TextSize,
    /// The slot of the assigned value this write took, for a destructuring target: `[$a, $b] = $row`
    /// gives `$b` the keys `["1"]`. Empty for the ordinary write, which takes the whole value.
    pub(crate) slot: Vec<phrost_model::Name>,
    /// Whether this write is *below* the read and reaches it round a loop.
    ///
    /// It ran on the pass before, so anything that rebinds the name between the loop's start and
    /// the read has run since -- and then the carried value is gone rather than joined. See where
    /// this is filtered in [`Scope::assignment_before`].
    pub(crate) carried: bool,
    /// Whether the write is inside a loop the read is outside of.
    ///
    /// Then the path that skipped it includes one where the loop body never ran, so no guard
    /// written inside describes it -- see [`crate::facts::BodyFacts::skipped_a_loop`].
    pub(crate) repeated: bool,
    /// Where the branch it is in ends, for the guard that may stand between the two.
    ///
    /// See [`crate::facts::BodyFacts::branch_end`]: the operand this write contributes is what the
    /// name holds where control leaves the branch. The whole branch, because that is read from
    /// inside it -- see [`crate::facts::BodyFacts::branch_of`].
    pub(crate) ends: Option<phrost_model::TextRange>,
    /// Whether a `break` or `continue` beside the write skips the read too -- see
    /// [`crate::facts::BodyFacts::same_pass`].
    pub(crate) same_pass: bool,
    /// Whether the write went into an element of the name rather than into the name: what it
    /// leaves is the name as it stood, made an array where it was a `null` or a `false` -- see
    /// [`crate::path::PathRoot::ElementWrittenInto`].
    pub(crate) into_element: bool,
}

/// Which construct introduced the value a name holds here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BindingKind {
    Parameter,
    Assignment,
    /// `foreach ($items as $one)`.
    Foreach,
    /// `catch (Throwable $e)`.
    Catch,
    /// An `instanceof` guard or an `assert` refined a name something else introduced.
    Narrowing,
    /// `/** @var T $x */` written on a line of its own.
    Annotated,
    /// `static $x;` or `global $x;` -- the only way a local is introduced without being written to.
    Declared,
    /// Passed to a call that wrote it back: `preg_match($p, $s, $matches)`.
    ///
    /// The one binding that is not written anywhere in this body as a write. Which argument is by
    /// reference is the callee's business and no layer below the index can say -- so this is
    /// reached only when nothing else bound the name at all, where the alternatives are that the
    /// parameter is by reference or that the code reads a variable nothing set, and the second is
    /// what `unbound-variable` is for.
    Argument,
}

impl BindingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Parameter => "parameter",
            Self::Assignment => "assigned",
            Self::Foreach => "loop variable",
            Self::Catch => "caught",
            Self::Narrowing => "narrowed by a guard",
            Self::Annotated => "annotated",
            Self::Declared => "declared",
            Self::Argument => "written back through a call",
        }
    }
}

/// Where the local named `name` at `offset` got its value, and what introduced it.
///
/// Searched innermost scope outward, and within a scope most recent binding first: an assignment
/// before the cursor beats the parameter it overwrote, and a closure's own parameter beats an outer
/// one of the same name.
///
/// Position decides which of several writes is the latest; whether a write is in effect at all is a
/// question about *branches*, and [`crate::reach`] answers it. A write control had to go through
/// replaces what came before it. One written in a branch the position is not in only *may* have
/// run, so it joins what the name already held instead of replacing it -- `if ($c) { $x = new A(); }
/// $x->` still names A, because nothing else ever wrote `$x`, while `if ($c) { $v = trim($v); } else
/// { $v-> }` leaves the parameter's own type where the branch does not reach.
pub fn local_binding(
    hir: &FileHir,
    offset: TextSize,
    name: &str,
    never: crate::walk::NeverReturns<'_>,
    asserts: crate::walk::AssertsArguments<'_>,
) -> Option<LocalBinding> {
    let chain = Scope::chain_at(hir, offset);

    for (index, scope) in chain.iter().enumerate().rev() {
        // The three constructs that can bind a name more than once in one scope, ranked by where
        // each is written. Position and not precedence: a narrowing counts as a binding, so
        // `if ($x instanceof Repo) { $x = new Other(); $x-> }` is an `Other` -- and by the same rule
        // `$offer = $this->selected(); ... foreach ($offers as $offer)` is the loop's element inside
        // the loop, where ranking the loop below any assignment used to give the whole body the
        // wrong type.
        //
        // Ties go to the later entry in this list, which is why the narrowing is last: the one way
        // two of these land on the same position is `if ($file = $this->load())`, where the guard is
        // about the value the assignment produced and is the more specific claim.
        let ranked = [
            scope
                .foreach_binding(hir, offset, name)
                .map(|(at, value)| (at, value, BindingKind::Foreach)),
            scope
                .assignment_before(hir, offset, name, never, asserts)
                .map(|(at, value)| (at, value, BindingKind::Assignment)),
            // A loop over the name by reference writes it without an assignment, and is ranked
            // where the loop ends: an assignment after it replaces what it wrote, and one before it
            // is what it read.
            scope
                .rewritten_by_reference(hir, offset, name, never)
                .map(|(at, value)| (at, value, BindingKind::Assignment)),
            // A call lowering knows fills the name, ranked where it is written like an assignment:
            // `$m = []; preg_match($p, $s, $m);` holds the match, and `if (!$m) { return; }` after
            // it narrows what the call left rather than the literal before it.
            scope
                .written_back_before(hir, offset, name, never)
                .map(|(at, value)| (at, value, BindingKind::Argument)),
            scope
                .narrowing_at(hir, offset, Subject::Local(name), never, asserts)
                .map(|(at, value)| (at, value, BindingKind::Narrowing)),
            // Last in the list, so that a `/** @var T $x */` written directly above an assignment
            // wins the tie: the annotation is the author saying the assignment's own type is not
            // what they mean. Both give the same answer when the assignment consumed the same
            // nameless tag, so the tie only matters for a named one.
            scope
                .annotation_before(hir, offset, name)
                .map(|(at, value)| (at, value, BindingKind::Annotated)),
            // Inside the clause, ranked where its variable is written like any other write: a
            // `$e = null;` above the `try` is earlier and replaced, which ranking the clause below
            // every write got backwards -- the caught exception read as the null inside its own
            // handler.
            scope.catch_binding(hir, offset, name).and_then(|(at, ty)| {
                Some((
                    at,
                    ValuePath::of(PathRoot::Written(ty?)),
                    BindingKind::Catch,
                ))
            }),
        ];
        let mut best: Option<(TextSize, ValuePath, BindingKind)> = None;
        for candidate in ranked.into_iter().flatten() {
            if best.as_ref().is_none_or(|(at, ..)| *at <= candidate.0) {
                best = Some(candidate);
            }
        }
        if let Some((at, value, BindingKind::Assignment)) = &best
            && Scope::empty_literal(hir, value)
        {
            // A `foreach` target written through the name -- `foreach ($lists as $into[])` -- fills
            // it where neither the slot writes nor the calls see, and so does a reference taken of
            // it or a destructuring into one of its slots: there `[]` says no more than the bare
            // `array` it always read as.
            let facts = BodyFacts::of(hir);
            let unseen = facts.foreach_may_bind(scope.body(), name)
                || facts.written_unseen(scope.body(), name);
            let filled = match unseen {
                true => Some(ValuePath::of(PathRoot::Builtin(
                    phrost_model::BuiltinTy::Array,
                ))),
                false => scope.maybe_filled_since(hir, *at, offset, name, never),
            };
            if let Some(filled) = filled {
                best = Some((*at, filled, BindingKind::Assignment));
            }
        }
        // A `catch` that binds the name and falls through is a write the code after its `try` may
        // have come by -- unless something gave the name a value since. See `crate::caught`.
        if let Some(caught) = scope.caught_before(hir, offset, name, never)
            && best.as_ref().is_none_or(|(at, ..)| *at < caught.start)
        {
            let writes = caught
                .ends
                .iter()
                .map(|&at| crate::path::WriteSite {
                    value: ValuePath::of(PathRoot::Local(caught.name.clone())),
                    at,
                })
                .collect();
            return Some(LocalBinding {
                value: ValuePath::of(PathRoot::MaybeWritten {
                    writes,
                    otherwise: match caught.body_leaves {
                        true => crate::path::Otherwise::Impossible,
                        false => crate::path::Otherwise::Unproved,
                    },
                    read: Box::new(ValuePath::of(PathRoot::Local(caught.name))),
                    before: caught.before,
                }),
                kind: BindingKind::Catch,
                written_at: Some(caught.start),
            });
        }
        if let Some((at, value, kind)) = best {
            return Some(LocalBinding {
                value,
                kind,
                // A call's write is read where it is asked about, as the by-reference root always
                // was: its reader walks the calls before the position it is given, and a position
                // inside the call's own statement is before none of them.
                written_at: (kind != BindingKind::Argument).then_some(at),
            });
        }

        if let Some((_, bound)) = scope.catch_binding(hir, offset, name) {
            return bound
                .map(PathRoot::Written)
                .map(ValuePath::of)
                .map(|value| LocalBinding {
                    value,
                    kind: BindingKind::Catch,
                    written_at: None,
                });
        }
        if let Some((declared, is_variadic, subclassed)) = scope.parameter(hir, name) {
            // A callback's parameter, where its own declaration says nothing useful about what it
            // receives and the call it was passed to does. Any position, not only the first: the
            // callee's declared signature speaks about every one of them, and the container
            // heuristic that only speaks about the first says so itself by carrying no siblings
            // past it.
            if !is_variadic
                && declared.is_none_or(|id| is_a_bare_container(hir, id))
                && matches!(
                    scope.kind(),
                    ScopeKind::Closure { .. } | ScopeKind::ArrowFunction
                )
                && let Some(position) = scope.parameter_position(hir, name)
            {
                // Called where it is written: the parameter holds that call's argument, read as of
                // the call, where the argument's own names are bound.
                if declared.is_none()
                    && let Some((value, at)) = invoked_argument(hir, scope, position)
                {
                    return Some(LocalBinding {
                        value,
                        kind: BindingKind::Parameter,
                        written_at: Some(at),
                    });
                }
                if let Some(value) = callback_parameter(hir, scope, position, declared) {
                    return Some(LocalBinding {
                        value,
                        kind: BindingKind::Parameter,
                        written_at: None,
                    });
                }
            }
            // A method's parameter with no type of its own: what it holds is whatever the
            // declaration it overrides says, and that is a question for a layer with a hierarchy.
            // Only a declaration's own scope, because a closure overrides nothing.
            if declared.is_none()
                && !is_variadic
                && matches!(scope.kind(), ScopeKind::Declaration)
                && let Some(position) = scope.parameter_position(hir, name)
                && let Ok(position) = u16::try_from(position)
            {
                return Some(LocalBinding {
                    value: ValuePath::of(PathRoot::InheritedParameter { position }),
                    kind: BindingKind::Parameter,
                    written_at: None,
                });
            }
            if !is_variadic && let Some((native, doc)) = subclassed {
                return Some(LocalBinding {
                    value: ValuePath::of(PathRoot::DocumentedParameter { native, doc }),
                    kind: BindingKind::Parameter,
                    written_at: None,
                });
            }
            return declared
                .map(match is_variadic {
                    true => PathRoot::VariadicValues,
                    false => PathRoot::Written,
                })
                .map(ValuePath::of)
                .map(|value| LocalBinding {
                    value,
                    kind: BindingKind::Parameter,
                    written_at: None,
                });
        }
        // `global $config;` imports the file's own top-level variable, and the top level is the
        // only thing in reach that says what it holds. Last, because a write inside the scope is a
        // write to that same global and the searches above already found it.
        if let Some(bound) = scope.imported_global(hir, offset, name, never, asserts) {
            return Some(bound);
        }
        // Nothing here binds it, so whether it can be the enclosing scope's is the capture rule.
        if index == 0 || !scope.reaches_outward(hir, name) {
            break;
        }
    }

    // A call that wrote through a by-reference parameter. After every scope has been tried, because
    // `foo($bar)` is how PHP writes an out-parameter and the variable exists *because* of the call --
    // there is no assignment, no parameter and no loop for the search above to find. A call that
    // turns out to take its argument by value says nothing, so ranking this with the assignments
    // would let it hide one.
    //
    // Once, and not once per scope: the search above visits a scope per level, and a captured name
    // is unbound in every one of them. Walking there cost 1.8 ms of the diagnostics budget for an
    // answer that cannot differ between levels.
    crate::narrowing::passed_by_reference(hir, offset, name).map(|value| LocalBinding {
        value,
        kind: BindingKind::Assignment,
        written_at: None,
    })
}

/// What a callback's parameter receives, read off the call the callback was passed to.
///
/// Both sources the reader ranks, gathered here because both are facts about the same call: which
/// argument the callback was written as, and what the other arguments hold. See
/// [`PathRoot::CallbackParameter`] for why they travel together rather than as two roots.
fn callback_parameter(
    hir: &FileHir,
    scope: &Scope,
    parameter: usize,
    declared: Option<phrost_hir::TypeRefId>,
) -> Option<ValuePath> {
    let inside = hir.body(scope.body()).range;
    let expr = crate::calls::enclosing_call_expr(hir, inside)?;
    let call = crate::calls::site_of(hir, expr)?;
    // The argument this scope is written inside, which is the callback itself.
    let (argument, written_as) = call
        .arguments
        .iter()
        .enumerate()
        .find(|(_, argument)| hir.expr(argument.value).range().contains_range(inside))?;
    // Every other argument, whichever parameter is being asked about: with several containers the
    // written order is what pairs them with the callback's parameters, and only the reader can tell
    // which of them is a container.
    let siblings = call
        .arguments
        .iter()
        .filter(|other| !hir.expr(other.value).range().contains_range(inside))
        .filter_map(|other| crate::path::value_path_of(hir, other.value))
        .collect::<Vec<_>>();

    Some(ValuePath::of(PathRoot::CallbackParameter {
        parameter,
        callee: Box::new(callee_of_target(call.target)?),
        argument,
        argument_name: written_as.name.clone(),
        siblings,
        at: call.range.start(),
        declared,
        source: crate::CallSource::of(expr),
    }))
}

/// What a closure called where it is written -- `(function ($rows) { ... })($this->rows())` -- is
/// handed as a parameter: the call's argument at that position, and where the call starts.
///
/// Positional arguments only. A named or spread argument before the position makes which argument
/// lands there a question of the closure's parameter names or of an array's length, and answering
/// it by position would hand the parameter somebody else's value.
fn invoked_argument(
    hir: &FileHir,
    scope: &Scope,
    parameter: usize,
) -> Option<(ValuePath, phrost_model::TextSize)> {
    let inside = hir.body(scope.body()).range;
    let expr = crate::calls::enclosing_call_expr(hir, inside)?;
    let call = crate::calls::site_of(hir, expr)?;
    if !matches!(call.target, crate::calls::CallTarget::Invoked(_))
        || !call.callee_range.contains_range(inside)
    {
        return None;
    }
    let passed = call.arguments.get(..=parameter)?;
    if passed
        .iter()
        .any(|argument| argument.name.is_some() || argument.spread)
    {
        return None;
    }
    let value = crate::path::value_path_of(hir, passed[parameter].value)?;
    Some((value, call.range.start()))
}

/// The same callee, described the way a declaration lookup wants it.
///
/// Two vocabularies for one thing, and this is the seam between them: [`crate::calls::CallTarget`]
/// is how a call reads to anything walking the file, and [`crate::narrowing::Callee`] is what the
/// three roots that need a callee's *declaration* carry. Kept a conversion rather than a shared
/// type because the two are asked at different moments -- a call site exists whether or not
/// anybody will look the callee up.
/// `None` for a call through a value: `Callee` is what a *declaration lookup* carries, and there is
/// no name to look one up by. A closure's parameter list is reachable, but only from the view and
/// only for one written in the same file -- which is a different question from the one these roots
/// ask.
pub(crate) fn callee_of_target(
    target: crate::calls::CallTarget,
) -> Option<crate::narrowing::Callee> {
    Some(match target {
        crate::calls::CallTarget::Member { receiver, name } => {
            crate::narrowing::Callee::Member { receiver, name }
        }
        crate::calls::CallTarget::Function(reference) => {
            crate::narrowing::Callee::Function(reference)
        }
        crate::calls::CallTarget::Constructor(class) => {
            crate::narrowing::Callee::Constructed(class)
        }
        crate::calls::CallTarget::Invoked(_) => return None,
    })
}

/// What a parameter declares: the type read, whether it is variadic, and a hint and a docblock
/// naming classes beside it for the view to choose between.
type DeclaredParameter = (
    Option<phrost_hir::TypeRefId>,
    bool,
    Option<(phrost_hir::TypeRefId, phrost_hir::TypeRefId)>,
);

/// `array` or `iterable` with nothing said about what is in it.
///
/// A callback parameter written that way says only that it takes a container, which the call site
/// can say more precisely: `array_map(fn (array $row) => ..., $rows)` where `$rows` is a
/// `list<array{id: int}>` receives the shape.
fn is_a_bare_container(hir: &FileHir, id: phrost_hir::TypeRefId) -> bool {
    match hir.type_ref(id) {
        phrost_hir::TypeRefData::Builtin(
            phrost_model::BuiltinTy::Array | phrost_model::BuiltinTy::Iterable,
        ) => true,
        phrost_hir::TypeRefData::Nullable(inner) => is_a_bare_container(hir, *inner),
        _ => false,
    }
}

/// Whether something binds `name` on some path that reaches `offset`, whatever it binds it to.
///
/// The question [`local_binding`] cannot answer by being empty, because it is empty for two
/// reasons: nothing bound the name, or what bound it is no path -- `$result = $repo->{$method}()`,
/// an untyped parameter. A join's skipped path holds nothing in the first case and a value of
/// unknown type in the second, and telling them apart is what keeps the join from looking surer
/// than the code. Positional and reaching, unlike [`locals_in_scope`]: a write in an arm that always
/// returns is behind the reader, and binds nothing it can see.
pub fn bound_on_some_path(
    hir: &FileHir,
    offset: TextSize,
    name: &str,
    never: crate::walk::NeverReturns<'_>,
) -> bool {
    let facts = BodyFacts::of(hir);
    Scope::chain_at(hir, offset).iter().any(|scope| {
        scope.parameter(hir, name).is_some()
            || facts
                .writes_that_may_root_at(scope.body(), Some(name))
                .any(|site| {
                    site.root.as_ref().is_some_and(|root| root.as_str() == name)
                        && site.range.end() <= offset
                        && matches!(
                            hir.expr(site.expr),
                            ExprData::Assign { target, .. }
                                if matches!(hir.expr(*target), ExprData::Variable { .. })
                        )
                        && facts.reach_of(hir, site, offset, never).is_some()
                })
    })
}

/// What a loop's value binding holds at `offset`: the element inside the loop, and past it the
/// element or whatever the name held before -- the loop may not have run. `$value` beside an `int
/// $value` parameter and a `foreach ($column as $value)` behind an `if` read as only the element,
/// which is the confident answer the code does not give.
fn after_the_loop(
    element: ValuePath,
    at: TextSize,
    loop_range: phrost_model::TextRange,
    offset: TextSize,
    name: Name,
) -> ValuePath {
    if offset <= loop_range.end() {
        return element;
    }
    ValuePath::of(PathRoot::MaybeWritten {
        writes: vec![crate::path::WriteSite { value: element, at }],
        otherwise: Otherwise::Unproved,
        read: Box::new(ValuePath::of(PathRoot::Local(name))),
        before: loop_range.start(),
    })
}

/// Every local bound at `offset`, nearest scope first.
///
/// What completion after a `$` offers. Names only: a type is a separate question and most of these
/// do not have one — an untyped parameter is still a variable someone can finish typing.
///
/// Order is scope by scope from the inside out, and within a scope in the order names appear, so a
/// closure's own parameters come before what it captured. Duplicates are dropped, keeping the
/// innermost: an inner binding is the one that name means here.
pub fn locals_in_scope(hir: &FileHir, offset: TextSize) -> Vec<Name> {
    let mut names = Vec::new();

    for (index, scope) in Scope::chain_at(hir, offset).iter().enumerate().rev() {
        for &id in hir.param_list(scope.params()) {
            push_unique(&mut names, hir.param(id).name.clone());
        }
        scope.bound_names(hir, offset, &mut names);

        // Past a closure that captures nothing, an outer name is not in scope at all.
        if index > 0 && !scope.reaches_anything() {
            break;
        }
    }

    names
}

fn push_unique(names: &mut Vec<Name>, name: Name) {
    if !names.contains(&name) {
        names.push(name);
    }
}

/// The expression a destructuring takes for `slot`, where the value is a literal that names it.
///
/// `[$name, $count] = [$row->name(), 0]` gives `$count` the `0` and nothing wider. Reading it as
/// `<literal>[1]` instead would answer with the literal's *element* type, which is the union of
/// everything in it -- wider than the truth, and a union carrying an alternative the parameter
/// refuses is a report on code that passes the one that fits. Two findings on one real project's
/// tests said exactly that.
///
/// `None` for anything this cannot follow exactly: a spread, a computed key, or a literal that mixes
/// a written key with bare elements, where PHP re-numbers what follows and this does not model it.
fn slot_expression(hir: &FileHir, value: ExprId, slot: &[phrost_model::Name]) -> Option<ExprId> {
    let mut current = value;
    for key in slot {
        let ExprData::ArrayLiteral { elements, .. } = hir.expr(current) else {
            return None;
        };
        let mut ordinal = 0usize;
        let mut keyed = false;
        let mut bare = false;
        let mut found = None;
        for &element in hir.expr_list(*elements) {
            match hir.expr(element) {
                ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::LiteralKey { name, .. },
                    value,
                    ..
                } => {
                    keyed = true;
                    if name == key {
                        found = Some(*value);
                    }
                }
                // A spread contributes however many elements another array holds, and a computed key
                // names a slot this layer cannot identify. Either way the positions after it are
                // unknown.
                ExprData::ArrayElement { .. } => return None,
                _ => {
                    if key.as_str().parse::<usize>() == Ok(ordinal) {
                        found = Some(element);
                    }
                    bare = true;
                    ordinal += 1;
                }
            }
        }
        if keyed && bare {
            return None;
        }
        current = found?;
    }
    Some(current)
}

/// The path with a destructuring target's keys applied to it.
///
/// `[$a, $b] = $row` gives `$b` the value `$row[1]`, and the keys are steps on the same path rather
/// than a root of their own -- what is destructured is itself a path, which is the reason
/// [`PathStep::Element`] is a step. Empty keys leave the path exactly as it was, which is every
/// ordinary write.
pub(crate) fn destructured_value(
    hir: &FileHir,
    assignment: ExprId,
    slot: &[phrost_model::Name],
) -> Option<ValuePath> {
    if !slot.is_empty()
        && let ExprData::Assign { value, .. } = hir.expr(assignment)
        && let Some(exact) = slot_expression(hir, *value, slot)
    {
        return path_of(hir, exact);
    }
    // What the write put in the name, which for `$i++` is not what the expression hands back: the
    // postfix's value is the target before the step, and reading the binding through it made the
    // name its own previous value -- `$n = 0; $n++;` still `0`, invisible while a literal `0` was
    // a bare `int` and plainly wrong once it is the value it spells.
    let written = match hir.expr(assignment) {
        ExprData::CompoundAssign {
            target,
            value: None,
            arithmetic: None,
            produces: None,
            ..
        } => ValuePath::of(crate::path::PathRoot::Stepped(Box::new(path_of(
            hir, *target,
        )?))),
        _ => path_of(hir, assignment)?,
    };
    Some(into_slot(written, slot))
}

fn into_slot(path: ValuePath, slot: &[phrost_model::Name]) -> ValuePath {
    let mut path = path;
    for key in slot {
        path.steps
            .push(PathStep::Element(Some(crate::path::ElementKey::Literal(
                key.clone(),
            ))));
    }
    path
}

/// The name as the target spells it, for a destructuring target, where `bound_by` has no answer.
///
/// The variable the caller asked about, found again inside the target so the *interned* name travels
/// rather than the `&str` the lookup was made with.
fn bound_name(hir: &FileHir, target: ExprId, name: &str) -> phrost_model::Name {
    let mut found = None;
    crate::walk::visit_expression(hir, target, &mut |hir, expr| {
        if let ExprData::Variable { name: written, .. } = hir.expr(expr)
            && written.as_str() == name
            && found.is_none()
        {
            found = Some(written.clone());
        }
    });
    found.unwrap_or_else(|| unreachable!("the slot was found by the same name"))
}

/// Whether a loop target binds the whole of `name`, which is what makes it the loop's key or element.
///
/// `foreach ($lists as $into[])` writes one slot of `$into` per pass, and `$into` holds every
/// element rather than being one -- so read as the element, a list of lists came out a list of
/// whatever each list held, and `array_merge(...$into)` was reported for unpacking an `object`.
/// The name is still written by the loop, which [`Scope::foreach_binds`] answers on its own.
fn binds_whole(bound: crate::binding::Bound<'_>, name: &str) -> bool {
    matches!(bound, crate::binding::Bound::Whole(whole) if whole.as_str() == name)
}
