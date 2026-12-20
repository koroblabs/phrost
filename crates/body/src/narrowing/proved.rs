//! What a guard claims: the subject a claim is about, the `Proved` vocabulary and the collectors that
//! read claims out of a condition through `&&` and `||`.

use super::*;

/// What a guard can be about.
///
/// Two shapes because they cost different amounts to check. A local is a name, compared against the
/// variable a guard names -- one string comparison per guard, and the overwhelmingly common case.
/// Anything else is compared as a whole path, which means reading the guard's subject as a path
/// first: `if ($this->users[$uid] instanceof User)` narrows the expression it names, and that
/// expression is the only thing in the file that says what a bare `array` holds.
#[derive(Clone, Copy)]
pub(crate) enum Subject<'a> {
    Local(&'a str),
    Expression(&'a ValuePath),
}

impl Proved {
    /// An identity a flag wrote down, with its other side read where the flag is tested.
    ///
    /// `$same = $parent === $node->parentNode; if ($parent && $same)`: the claim is that the
    /// property is never what `$parent` cannot be, and what `$parent` cannot be is decided by the
    /// `$parent &&` beside the flag -- which is after the assignment, where the comparison put the
    /// question. Moved only for a bare local nothing wrote since the flag: then it holds the value
    /// it was compared as, and the test beside the flag is about that same value.
    pub(crate) fn compared_where_tested(
        self,
        hir: &FileHir,
        flags: Flags<'_>,
        written_end: TextSize,
        tested_at: TextSize,
    ) -> Self {
        match self {
            Self::SentinelsRefusedBy {
                of,
                other,
                compared_at,
            } if compared_at < written_end
                && other.steps.is_empty()
                && matches!(other.root, PathRoot::Local(_))
                && !flags.rewritten(hir, Subject::Expression(&other), written_end) =>
            {
                Self::SentinelsRefusedBy {
                    of,
                    other,
                    compared_at: tested_at,
                }
            }
            other => other,
        }
    }
}

impl<'a> Subject<'a> {
    /// Whether a memo's key names this subject.
    pub(crate) fn is_key(self, key: &crate::proved_memo::SubjectKey) -> bool {
        match (self, key) {
            (Self::Local(name), crate::proved_memo::SubjectKey::Local(kept)) => name == &**kept,
            (Self::Expression(path), crate::proved_memo::SubjectKey::Path(kept)) => path == kept,
            _ => false,
        }
    }

    /// A hash of the subject, the same for every spelling [`Self::is_key`] would accept.
    pub(crate) fn hash_key(self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = rustc_hash::FxHasher::default();
        match self {
            Self::Local(name) => (0_u8, name).hash(&mut hasher),
            Self::Expression(path) => (1_u8, path).hash(&mut hasher),
        }
        hasher.finish()
    }

    /// The subject as an owned key, for the memo.
    pub(crate) fn key(self) -> crate::proved_memo::SubjectKey {
        match self {
            Self::Local(name) => crate::proved_memo::SubjectKey::Local(name.into()),
            Self::Expression(path) => crate::proved_memo::SubjectKey::Path(path.clone()),
        }
    }

    /// Whether a write site could be about this subject, judged by the variable under its target:
    /// the cheap test that keeps [`Self::is`] from being asked about every write in the body.
    /// The variable [`Self::may_be_written_by`] tests a write's root against, if it tests one.
    pub(crate) fn written_root(self) -> Option<&'a str> {
        match self {
            Self::Local(name) => Some(name),
            Self::Expression(path) => match &path.root {
                PathRoot::Local(name) => Some(name.as_str()),
                PathRoot::This => Some("this"),
                _ => None,
            },
        }
    }

    pub(crate) fn may_be_written_by(self, site: &crate::facts::WriteSite) -> bool {
        match self {
            Self::Local(name) => site.rooted_at(name),
            Self::Expression(path) => match &path.root {
                PathRoot::Local(name) => site.rooted_at(name.as_str()),
                PathRoot::This => site.rooted_at("this"),
                _ => true,
            },
        }
    }

    /// Whether `expr` is the thing this subject refers to.
    pub(crate) fn is(self, hir: &FileHir, expr: ExprId) -> bool {
        match self {
            Self::Local(name) => {
                matches!(hir.expr(expr), ExprData::Variable { name: written, .. } if written.as_str() == name)
            }
            // A path built from two occurrences of the same expression compares equal as long as
            // nothing in it carries a syntax id -- which properties, elements, locals and `$this`
            // do not. A guard on `Foo::get()` therefore does not narrow a second `Foo::get()`, and
            // that is a miss rather than a wrong answer.
            Self::Expression(path) => {
                path_of(hir, expr).is_some_and(|written| same_slot(&written, path))
            }
        }
    }

    /// Whether assigning to `target` replaces what this subject names: the subject itself, or a
    /// value it is reached through -- `$h = $other` replaces `$h->source` as surely as writing the
    /// field does. A write *below* the subject, `$item->name = ''`, leaves it the same value.
    ///
    /// A destructuring target replaces whatever any of its leaves does: `[, $events] = $next` writes
    /// `$events` exactly as `$events = $next[1]` would. Read only as a path, the pattern named
    /// nothing, so an assertion about `$events[0]` made before it survived and outranked the one
    /// made after -- a value reported as the class the *previous* response held.
    pub(crate) fn replaced_by(self, hir: &FileHir, target: ExprId) -> bool {
        if let ExprData::ArrayLiteral { elements, .. } = hir.expr(target) {
            return hir.expr_list(*elements).iter().any(|&element| {
                matches!(hir.expr(element), ExprData::ArrayElement { value, .. }
                    if self.replaced_by(hir, *value))
            });
        }
        match self {
            Self::Local(_) => self.is(hir, target),
            Self::Expression(path) => {
                path_of(hir, target).is_some_and(|written| crate::path::covers_slot(&written, path))
            }
        }
    }

    /// The same, looking through an assignment to the name it wrote.
    ///
    /// `if (($user = $this->getUser($email)) instanceof User)` is one expression doing two things,
    /// and what the code after it reads is `$user`. Only the *match* looks through: the path the
    /// claim carries stays the assignment's, for the reason the `ExprData::Assign` arm of
    /// [`proved_about`] gives -- asking what the name held at the guard would be asking from before
    /// the assignment ran.
    pub(crate) fn wrote(self, hir: &FileHir, expr: ExprId) -> bool {
        match hir.expr(expr) {
            ExprData::Assign { target, .. } => self.is(hir, *target),
            _ => self.is(hir, expr),
        }
    }

    /// This subject's own path, when `expr` is a value reached *through* it.
    ///
    /// `$row['vin']` for `$row`, `$this->row['vin']` for `$this->row`. Strictly through: a path
    /// equal to the subject's is [`Self::is`]'s answer and not this one.
    ///
    /// Asked only by the two callers reading a construct that answers for a whole *path* rather than
    /// reading it -- `isset` and `??`. No operator qualifies: `$row['vin'] !== null` had to read
    /// `$row` to get its operand, and is itself the site that would warn.
    pub(crate) fn reached_through(self, hir: &FileHir, expr: ExprId) -> Option<ValuePath> {
        let written = path_of(hir, expr)?;
        if written.steps.is_empty() {
            return None;
        }
        let mine = match self {
            Self::Local(name) => match &written.root {
                PathRoot::Local(local) if local.as_str() == name => {
                    ValuePath::of(written.root.clone())
                }
                _ => return None,
            },
            Self::Expression(path) => {
                if path.steps.len() >= written.steps.len()
                    || !crate::path::covers_slot(path, &written)
                {
                    return None;
                }
                (*path).clone()
            }
        };
        // `$this` is never null, so `isset($this->rows['a'])` proving it is not says nothing -- and
        // a claim about `$this` is not free: resolving one asks what `$this` was narrowed to, which
        // asks the guards again. Every other root here is a value that can be null.
        (mine.root != PathRoot::This || !mine.steps.is_empty()).then_some(mine)
    }
}

/// The class a condition asserts `subject` has, at the given polarity.
///
/// Polarity is what lets a guard be read backwards. `if (!($x instanceof T)) { return; }` proves `T`
/// for the code after it, and getting there means asking what the condition proves when it is
/// *false* — which is the same walk with the sign flipped.
///
/// De Morgan decides which connective carries an contract at which polarity. When the condition
/// holds, both halves of an `&&` hold and neither half of an `||` need; when it does not, both
/// halves of an `||` fail and neither half of an `&&` need.
/// What a guard proved about a value.
///
/// Three answers rather than one, because only the first names a class. A truthiness test does not
/// say what the value *is* -- something else already said that -- it says which of the things it
/// could be are now ruled out, and only the layer that knows the type can turn that into an answer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Proved {
    /// `$x instanceof T`, or an `assert` of one.
    ///
    /// Carries the path, because what the guard proves is not the whole of what the value is: a
    /// declaration that named something unrelated still holds, and the value is then both.
    ///
    /// `names` where the test admits a class name as well as an instance -- `is_subclass_of`, and
    /// `is_a` told `true` -- so the value is an instance of the class or a `class-string` of it, and
    /// which of the two is the type's to say.
    Class {
        of: ValuePath,
        class: ClassTarget,
        names: bool,
    },
    /// `if ($x)`, `if ($x !== null)`, `isset($x)`. Whatever the value was, it is not null.
    ///
    /// Carries the path because resolving it means asking about that value again, from before the
    /// guard, and a claim with no class in it does not say which value.
    ///
    /// `refused` says which of PHP's three groups of test it was; see
    /// [`PathRoot::NotNull`](crate::PathRoot::NotNull), where the difference is spelled out.
    NotNull { of: ValuePath, refused: Refused },
    /// `$x !== ''`, and the else of `$x === ''` -- the value is not the empty string, and nothing
    /// is said about null. See [`PathRoot::NotEmptyString`](crate::PathRoot::NotEmptyString).
    NotEmptyString {
        of: ValuePath,
        /// What the strings are known to hold at least as much as -- see the root.
        like: Option<ExprId>,
    },
    /// `if (!$x)`, `if ($x === null)`, `empty($x)` -- and the other side of every guard above.
    ///
    /// `strictly` when the test named null rather than falsehood; see
    /// [`PathRoot::Null`](crate::PathRoot::Null).
    Null { of: ValuePath, strictly: bool },
    /// `if (!($x instanceof T))`, and the else of every `instanceof` guard.
    ///
    /// `exactly` when only `T` itself was ruled out and not what extends it: `$x::class !==
    /// T::class`. That says nothing unless `T` is final, which only the type layer knows.
    NotClass {
        of: ValuePath,
        class: ClassTarget,
        exactly: bool,
    },
    /// `if ($x instanceof A || $x instanceof B)` -- the value is one of them.
    ///
    /// Several, and not one repeated: a single `instanceof` narrows what the declaration said and
    /// may compose with it, while several say only which of the declared alternatives are still
    /// possible -- and which those are is a question about what the declaration listed.
    OneOfClasses {
        of: ValuePath,
        classes: Vec<ClassTarget>,
    },
    /// Several claims about one value, any of which may be the one that held.
    ///
    /// The general form [`Self::OneOfClasses`] is one case of: that one is every operand being an
    /// `instanceof`, and this is every operand being *anything about the same value*.
    /// `is_string($x) || $x instanceof Foo` proves `string|Foo` and neither operand proves it
    /// alone, and `!is_string($x) && !$x instanceof Foo` proves the same union past a `throw` --
    /// the negation of a conjunction of negations is the disjunction, which is how an early-return
    /// guard with two alternatives is written.
    ///
    /// Kept beside `OneOfClasses` rather than replacing it. That one asks *which of the
    /// declaration's alternatives are left*, which is a question about the declared union; this
    /// resolves each operand's own narrowing and unions the answers. Both are right and they are
    /// not the same reading -- see `OneOfClasses` for why several `instanceof` need the first.
    EitherOf(Vec<Proved>),
    /// The value as it was where the guard was written, nothing proved about it: one operand of an
    /// [`Self::EitherOf`] whose path left the value alone -- see [`kept_or_rebound`].
    Unchanged { of: ValuePath },
    /// `if (is_string($x))` and the rest of PHP's type predicates.
    Kind {
        of: ValuePath,
        kind: phrost_model::BuiltinTy,
        holds: bool,
        /// Whether the test *names* the kind, or only rules some alternatives of it out.
        ///
        /// `is_string($x)` names it: on the branch that passed, the value is a string whatever the
        /// declaration said, so the guard is the whole answer where the declaration said something
        /// else. `!in_array($x, ['a', 'b'], true)` does not -- it rules two values out, and reading
        /// that as "an object" is sound only as a filter over alternatives a declaration already
        /// listed. See [`in_array_of_non_objects`], which is the one claim here written that way.
        settled: bool,
        /// The string or int literal an identity that held was against, where there was one:
        /// `$dir === 'asc'` is a string, and of a `'asc'|'desc'` it is the one value. `None` for
        /// every other way of naming a kind.
        value: Option<ExprId>,
    },
    /// `gettype($x) === 'integer'` and the side where it failed: [`Self::Kind`], with the kind
    /// spelled by a string literal this crate cannot read. See
    /// [`PathRoot::OfTypeName`](crate::PathRoot::OfTypeName).
    TypeName {
        of: ValuePath,
        literal: ExprId,
        holds: bool,
    },
    /// A test that held and names no single kind: which sentinels it ruled out, and the kinds no
    /// value passing it can be. `is_numeric($x)` leaves no null, `false`, object, array or
    /// callable. See [`RulesOut`].
    ///
    /// One claim and not a `NotNull` with a `Kind` per kind nested on it, because each claim
    /// nested in another is a step of the reader's budget, and seven of them would spend half of
    /// it on one guard -- and because the path that skipped a write is described by the outermost
    /// claim alone, which would have kept one kind and forgotten the sentinels.
    NoneOfKinds {
        of: ValuePath,
        refused: Refused,
        kinds: &'static [phrost_model::BuiltinTy],
    },
    /// `isset($m[1])` or `!empty($m['name'])` that held, about `$m`: the container is there and
    /// is not a sentinel, as [`Self::NotNull`] says of anything a tested path is reached through --
    /// and it holds that key, so an `array{}` beside a shape that names it is gone. See
    /// [`PathRoot::HoldsKey`](crate::PathRoot::HoldsKey).
    HoldsKey {
        of: ValuePath,
        key: phrost_model::Name,
    },
    /// `is_string($box->value)` about `$box`: which of the classes the value may be have a
    /// property of that kind. A union of classes told apart by what a property holds, read the way
    /// a tagged union is. See [`PathRoot::MemberKind`](crate::PathRoot::MemberKind).
    MemberKind {
        of: ValuePath,
        property: phrost_model::Name,
        kind: phrost_model::BuiltinTy,
        holds: bool,
    },
    /// `array_key_exists($key, $map)` and `isset($map[$key])` that held: the key is one the
    /// container holds, and so of the kind its keys are. Only the side that held -- a key that is
    /// absent may be of any kind. See [`PathRoot::KeyOf`](crate::PathRoot::KeyOf).
    KeyOf { of: ValuePath, container: ValuePath },
    /// `in_array($x, $list, true)` that held: the value is one of the container's elements. Only
    /// the side that held and only strict -- see [`element_test`] and
    /// [`PathRoot::ElementOf`](crate::PathRoot::ElementOf).
    ElementOf { of: ValuePath, container: ValuePath },
    /// `$x !== [null]`, and the else of `$x === [null]`: the value is not that array. What it rules
    /// out of each slot depends on what the value's other slots hold, which is the type layer's to
    /// say -- see [`PathRoot::NotIdenticalTo`](crate::PathRoot::NotIdenticalTo).
    NotIdenticalTo { of: ValuePath, literal: ExprId },
    /// `$work['type'] === 'Illust'` about `$work`: see [`PathRoot::SlotIs`](crate::PathRoot::SlotIs).
    SlotIs {
        of: ValuePath,
        key: phrost_model::Name,
        literal: ExprId,
        holds: bool,
        strict: bool,
    },
    /// `$x == 'foo'` that held: see [`PathRoot::LooselyEqualTo`](crate::PathRoot::LooselyEqualTo).
    LooselyEqualTo { of: ValuePath, literal: ExprId },
    /// `$x === Status::Draft` that held, and `$order?->status === Status::Draft` about `$order`:
    /// whichever sentinel `other` cannot be, `of` is not -- see
    /// [`PathRoot::SentinelsRefusedBy`](crate::PathRoot::SentinelsRefusedBy). `compared_at` is
    /// where the identity was written, which is where `other` is read.
    SentinelsRefusedBy {
        of: ValuePath,
        other: ValuePath,
        compared_at: TextSize,
    },
    /// `if ($x->isSomething())`, where the method's docblock says what that proves.
    Asserted {
        receiver: ValuePath,
        method: phrost_model::Name,
        when_true: bool,
    },
    /// `if (Validator::isUser($x))`, `if ($validator->isUser($x))` -- a boolean call in a guard
    /// whose tag names one of its own *arguments* rather than the receiver it was called on.
    ///
    /// The mirror of [`Self::Asserted`]: there the call's own receiver is the value being narrowed
    /// and the class comes off it; here the call is on a different class and the narrowed value is
    /// argument `argument` instead. So this carries what was called and which position, not a
    /// class -- the reader resolves the callee's declaration to find the tag, the same lookup
    /// [`PathRoot::ByReference`](crate::PathRoot::ByReference) already needs for a written-through
    /// parameter. Not produced for a free function -- see
    /// [`asserted_argument_of`] and [`PathRoot::AssertedArgument`](crate::PathRoot::AssertedArgument).
    ///
    /// `when_true` here is the branch's own polarity, captured as `positive` was at the call site
    /// -- not the tag's. The two are only compared against each other once the tag itself is read,
    /// at resolution.
    AssertedArgument {
        of: ValuePath,
        callee: Callee,
        argument: usize,
        /// The parameter it was written under, for `f(value: $x)`. `None` for a positional
        /// argument.
        name: Option<phrost_model::Name>,
        when_true: bool,
    },
    /// `if ($config->hasCacheDirectory())` above `$config->cacheDirectory` -- a boolean method
    /// called on what the narrowed member is reached through, whose tag may speak for that member:
    /// `@phpstan-assert-if-true !null $this->cacheDirectory`.
    ///
    /// The third of the contract forms, beside [`Self::Asserted`] (the receiver itself) and
    /// [`Self::AssertedArgument`] (one of the arguments). Built only for a method some declaration
    /// of that name carries such a tag on -- see [`asserted_member_of`].
    AssertedMember {
        of: ValuePath,
        receiver: ValuePath,
        method: phrost_model::Name,
        /// The guard read a property rather than calling a method: `if ($sponsor->sponsored)`,
        /// whose `get` hook carries the tag.
        property: bool,
        /// The branch's polarity, compared against the tag's at resolution.
        when_true: bool,
    },
}

impl Proved {
    /// The same claim, about `to` wherever it was about `from`.
    ///
    /// For a guard read about one expression and true of another: a test of `$row['k'] ?? NULL`
    /// is read about the coalesce, and holds of `$row['k']` itself -- see
    /// [`proved_over_a_coalesce`].
    pub(crate) fn reaimed(mut self, from: &ValuePath, to: &ValuePath) -> Self {
        self.reaim(from, to);
        self
    }

    fn reaim(&mut self, from: &ValuePath, to: &ValuePath) {
        let swap = |path: &mut ValuePath| {
            if path == from {
                *path = to.clone();
            }
        };
        match self {
            Self::EitherOf(parts) => parts.iter_mut().for_each(|part| part.reaim(from, to)),
            Self::KeyOf { of, container } | Self::ElementOf { of, container } => {
                swap(of);
                swap(container);
            }
            Self::SentinelsRefusedBy { of, other, .. } => {
                swap(of);
                swap(other);
            }
            Self::Asserted { receiver, .. } => swap(receiver),
            Self::AssertedMember { of, receiver, .. } => {
                swap(of);
                swap(receiver);
            }
            Self::Class { of, .. }
            | Self::NotNull { of, .. }
            | Self::NotEmptyString { of, .. }
            | Self::Null { of, .. }
            | Self::NotClass { of, .. }
            | Self::OneOfClasses { of, .. }
            | Self::Kind { of, .. }
            | Self::TypeName { of, .. }
            | Self::NoneOfKinds { of, .. }
            | Self::HoldsKey { of, .. }
            | Self::MemberKind { of, .. }
            | Self::NotIdenticalTo { of, .. }
            | Self::SlotIs { of, .. }
            | Self::LooselyEqualTo { of, .. }
            | Self::Unchanged { of }
            | Self::AssertedArgument { of, .. } => swap(of),
        }
    }

    /// Two claims about one value, from one condition that proves both.
    ///
    /// An contract is *composed* rather than ranked, because what it proves is written on the method
    /// -- in another file, which this layer does not read. So `$x && $x->isSomething()` keeps both
    /// halves: the contract sits on top of the certain claim, and the layer that reads the tag uses
    /// it if there is one and keeps what was underneath if there is not.
    ///
    /// Ranking them instead was wrong in both directions, and both were measured on a real project.
    /// Preferring the contract lost the null-safety of `if ($this->offers &&
    /// $this->offers->hasAcceptedQuote())` for every untagged method -- 23 new findings inside written
    /// guards. Preferring the certain claim loses the subclass on
    /// `if ($app && $app->isBulkOrder())`, which is how eight methods of one Drupal class are
    /// used. Composing needs neither choice.
    ///
    /// Everything else nests, for the reason [`Self::about`] gives: both claims hold, so the second
    /// is about the value the first left. Ranking them instead dropped whichever was weaker, and
    /// `if ($value && !is_array($value))` is written by an author who has just ruled the null out --
    /// so a claim about the *kind* outranking one about the null threw away the null-safety they
    /// wrote.
    ///
    /// The one pair that still ranks is a claim that the value *is* null beside one that leaves a
    /// value. One condition proving both is contradictory and the code will answer for it; the
    /// useful reading is the one that leaves something to work with.
    pub(crate) fn and_also(self, other: Self, at: TextSize) -> Self {
        match (self, other) {
            // Either order, and two contracts nest the same way -- the outer one is asked about a
            // receiver the inner one already refined.
            //
            // `under` is first re-anchored on what the contract's receiver already carried, and the
            // contract goes on top of that. Replacing the receiver with `under` outright threw the
            // receiver away, and a receiver is where an earlier composition lives: in
            // `!$a || !$a->isPending() || !$this->m->isEditAllowed($a)` the first two operands
            // had composed into an `Asserted` whose receiver was `NotNull($a)`, and composing the
            // third put it on a bare `$a` -- so a three-operand guard proved less than a
            // two-operand one, and the null the first operand ruled out came back.
            (
                under,
                Self::Asserted {
                    receiver,
                    method,
                    when_true,
                },
            )
            | (
                Self::Asserted {
                    receiver,
                    method,
                    when_true,
                },
                under,
            ) => Self::Asserted {
                receiver: ValuePath::of(under.anchored_on(receiver).root(at)),
                method,
                when_true,
            },
            // The argument-form contract nests the same way, on its own `of` rather than on a
            // receiver: `$x && Validator::isUser($x)` composes `NotNull($x)` with the assertion by
            // re-anchoring `of` to what the first half already narrowed.
            (
                under,
                Self::AssertedArgument {
                    of,
                    callee,
                    argument,
                    name,
                    when_true,
                },
            )
            | (
                Self::AssertedArgument {
                    of,
                    callee,
                    argument,
                    name,
                    when_true,
                },
                under,
            ) => Self::AssertedArgument {
                of: ValuePath::of(under.anchored_on(of).root(at)),
                callee,
                argument,
                name,
                when_true,
            },
            // And the member form on its own `of`, for the same reason:
            // `$c->cache !== null && $c->hasCache()` keeps both.
            (
                under,
                Self::AssertedMember {
                    of,
                    receiver,
                    method,
                    property,
                    when_true,
                },
            )
            | (
                Self::AssertedMember {
                    of,
                    receiver,
                    method,
                    property,
                    when_true,
                },
                under,
            ) => Self::AssertedMember {
                of: ValuePath::of(under.anchored_on(of).root(at)),
                receiver,
                method,
                property,
                when_true,
            },
            // Two classes ruled out, and both hold: `!($x instanceof A || $x instanceof B)` is
            // `!A && !B`. Nested rather than ranked, the way an assertion is -- the outer claim is
            // about a value the inner one has already narrowed, and taking whichever was stronger
            // would rule out one class and forget the other.
            (inner @ Self::NotClass { .. }, Self::NotClass { class, exactly, .. }) => {
                Self::NotClass {
                    of: ValuePath::of(inner.root(at)),
                    class,
                    exactly,
                }
            }
            (kept @ Self::Null { .. }, Self::Null { .. }) => kept,
            (Self::Null { .. }, kept) | (kept, Self::Null { .. }) => kept,
            (inner, outer) => outer.about(ValuePath::of(inner.root(at))),
        }
    }

    /// This claim, made about `of` -- unless it already is, through the claims it nests.
    ///
    /// `$x === null || $x === '' || f($x)` failing composes the first two into a claim about `''`
    /// nested over one about null, both about `$x`; the third is a contract on `$x` too. Re-anchored
    /// with [`Self::about`], the nest was cut at its outermost claim and the null came back --
    /// which a guard of two operands never showed, since a lone claim has nothing nested to lose.
    fn anchored_on(self, of: ValuePath) -> Self {
        match self.subject().map(innermost) == Some(&of) {
            true => self,
            false => self.about(of),
        }
    }

    /// The claim with a held key forgotten: what `isset($m[1])` says of `$m` once the key is not
    /// what is being agreed on -- the sentinels are gone, as for any path reached through.
    pub(crate) fn sentinels_only(self) -> Self {
        match self {
            Self::HoldsKey { of, .. } => Self::NotNull {
                of,
                refused: Refused::TheSentinels,
            },
            other => other,
        }
    }

    /// Whether this claim is about what another claim left, rather than about a value as it was.
    pub(crate) fn nests(&self) -> bool {
        self.subject()
            .is_some_and(|of| of.steps.is_empty() && of.root.narrows().is_some())
    }

    /// The value this claim is about, as its own path says -- which may be another claim's root.
    fn subject(&self) -> Option<&ValuePath> {
        match self {
            Self::Class { of, .. }
            | Self::NotNull { of, .. }
            | Self::HoldsKey { of, .. }
            | Self::NotEmptyString { of, .. }
            | Self::Null { of, .. }
            | Self::NotClass { of, .. }
            | Self::OneOfClasses { of, .. }
            | Self::Kind { of, .. }
            | Self::TypeName { of, .. }
            | Self::NoneOfKinds { of, .. }
            | Self::MemberKind { of, .. }
            | Self::KeyOf { of, .. }
            | Self::ElementOf { of, .. }
            | Self::NotIdenticalTo { of, .. }
            | Self::SlotIs { of, .. }
            | Self::LooselyEqualTo { of, .. }
            | Self::SentinelsRefusedBy { of, .. }
            | Self::Unchanged { of }
            | Self::AssertedArgument { of, .. }
            | Self::AssertedMember { of, .. } => Some(of),
            Self::Asserted { receiver, .. } => Some(receiver),
            Self::EitherOf(_) => None,
        }
    }

    /// The same claim, about a value another claim has already narrowed.
    ///
    /// Nesting rather than ranking, because two guards are not two readings of one condition: `if
    /// (A) return; elseif (B) return;` leaves neither an A nor a B, and keeping whichever claim was
    /// stronger would rule one out and forget the other. That is the difference from
    /// [`Self::and_also`], which reads one condition that proves two things.
    ///
    /// A contract is re-anchored the same way: what it proves is still looked up on the method at
    /// resolution, and the receiver it is looked up *for* is the value the other claim narrowed --
    /// `if (!$a) return; elseif (!$a->isX()) return;` asks `isX`'s tag about a non-null `$a`.
    pub(crate) fn about(self, of: ValuePath) -> Self {
        match self {
            Self::Class { class, names, .. } => Self::Class { of, class, names },
            Self::Unchanged { .. } => Self::Unchanged { of },
            Self::NotClass { class, exactly, .. } => Self::NotClass { of, class, exactly },
            Self::OneOfClasses { classes, .. } => Self::OneOfClasses { of, classes },
            // Each operand re-anchored, because the disjunction is about whatever the other claim
            // narrowed: `if (!$a) return; elseif (!is_string($a) && !$a instanceof Foo) return;`
            // asks the union of a non-null `$a`.
            Self::EitherOf(operands) => Self::EitherOf(
                operands
                    .into_iter()
                    .map(|operand| operand.about(of.clone()))
                    .collect(),
            ),
            Self::Kind {
                kind,
                holds,
                settled,
                value,
                ..
            } => Self::Kind {
                of,
                kind,
                holds,
                settled,
                value,
            },
            Self::TypeName { literal, holds, .. } => Self::TypeName { of, literal, holds },
            Self::NoneOfKinds { refused, kinds, .. } => Self::NoneOfKinds { of, refused, kinds },
            Self::KeyOf { container, .. } => Self::KeyOf { of, container },
            Self::HoldsKey { key, .. } => Self::HoldsKey { of, key },
            Self::ElementOf { container, .. } => Self::ElementOf { of, container },
            Self::NotIdenticalTo { literal, .. } => Self::NotIdenticalTo { of, literal },
            Self::SlotIs {
                key,
                literal,
                holds,
                strict,
                ..
            } => Self::SlotIs {
                of,
                key,
                literal,
                holds,
                strict,
            },
            Self::LooselyEqualTo { literal, .. } => Self::LooselyEqualTo { of, literal },
            Self::SentinelsRefusedBy {
                other, compared_at, ..
            } => Self::SentinelsRefusedBy {
                of,
                other,
                compared_at,
            },
            Self::MemberKind {
                property,
                kind,
                holds,
                ..
            } => Self::MemberKind {
                of,
                property,
                kind,
                holds,
            },
            Self::NotNull { refused, .. } => Self::NotNull { of, refused },
            Self::NotEmptyString { like, .. } => Self::NotEmptyString { of, like },
            Self::Null { strictly, .. } => Self::Null { of, strictly },
            Self::Asserted {
                method, when_true, ..
            } => Self::Asserted {
                receiver: of,
                method,
                when_true,
            },
            Self::AssertedArgument {
                callee,
                argument,
                name,
                when_true,
                ..
            } => Self::AssertedArgument {
                of,
                callee,
                argument,
                name,
                when_true,
            },
            Self::AssertedMember {
                receiver,
                method,
                property,
                when_true,
                ..
            } => Self::AssertedMember {
                of,
                receiver,
                method,
                property,
                when_true,
            },
        }
    }

    /// The path root this becomes.
    ///
    /// `at` is where the guard was written, and the two truthiness roots carry it because resolving
    /// them means asking what the value was *before* the guard -- which is safe from there, because
    /// a guard does not reach its own position.
    pub(crate) fn root(self, at: TextSize) -> PathRoot {
        match self {
            Self::Class { of, class, names } => PathRoot::Narrowed {
                of: Box::new(of),
                at,
                class,
                names,
            },
            Self::NotNull { of, refused } => PathRoot::NotNull {
                of: Box::new(of),
                at,
                refused,
            },
            Self::HoldsKey { of, key } => PathRoot::HoldsKey {
                of: Box::new(of),
                at,
                key,
            },
            Self::NotEmptyString { of, like } => PathRoot::NotEmptyString {
                of: Box::new(of),
                at,
                like,
            },
            Self::Null { of, strictly } => PathRoot::Null {
                of: Box::new(of),
                at,
                strictly,
            },
            Self::NotClass { of, class, exactly } => PathRoot::NotOfClass {
                of: Box::new(of),
                at,
                class,
                exactly,
            },
            Self::OneOfClasses { of, classes } => PathRoot::OneOfClasses {
                of: Box::new(of),
                at,
                classes,
            },
            // Each operand's own root, read at the same position, and the union is the root the
            // view already knows how to resolve -- one value out of several, every operand of which
            // has to answer or the whole thing does.
            Self::EitherOf(operands) => PathRoot::EitherOf {
                operands: operands
                    .into_iter()
                    .map(|proved| crate::path::OperandSite {
                        value: match proved {
                            Self::Unchanged { of } => of,
                            proved => ValuePath::of(proved.root(at)),
                        },
                        at,
                    })
                    .collect(),
                unless: crate::path::Unless::Nothing,
            },
            // Only ever an operand of the one above; alone, the value read where it was written.
            Self::Unchanged { of } => PathRoot::EitherOf {
                operands: vec![crate::path::OperandSite { value: of, at }],
                unless: crate::path::Unless::Nothing,
            },
            Self::Kind {
                of,
                kind,
                holds,
                settled,
                value,
            } => PathRoot::OfKind {
                of: Box::new(of),
                at,
                kind,
                holds,
                settled,
                value,
            },
            Self::TypeName { of, literal, holds } => PathRoot::OfTypeName {
                of: Box::new(of),
                at,
                literal,
                holds,
            },
            Self::NoneOfKinds { of, refused, kinds } => PathRoot::NoneOfKinds {
                of: Box::new(of),
                at,
                refused,
                kinds,
            },
            Self::KeyOf { of, container } => PathRoot::KeyOf {
                of: Box::new(of),
                at,
                container: Box::new(container),
            },
            Self::ElementOf { of, container } => PathRoot::ElementOf {
                of: Box::new(of),
                at,
                container: Box::new(container),
            },
            Self::NotIdenticalTo { of, literal } => PathRoot::NotIdenticalTo {
                of: Box::new(of),
                at,
                literal,
            },
            Self::SlotIs {
                of,
                key,
                literal,
                holds,
                strict,
            } => PathRoot::SlotIs {
                of: Box::new(of),
                at,
                key,
                literal,
                holds,
                strict,
            },
            Self::LooselyEqualTo { of, literal } => PathRoot::LooselyEqualTo {
                of: Box::new(of),
                at,
                literal,
            },
            Self::SentinelsRefusedBy {
                of,
                other,
                compared_at,
            } => PathRoot::SentinelsRefusedBy {
                of: Box::new(of),
                at,
                other: Box::new(other),
                other_at: compared_at,
            },
            Self::MemberKind {
                of,
                property,
                kind,
                holds,
            } => PathRoot::MemberKind {
                of: Box::new(of),
                at,
                property,
                kind,
                holds,
            },
            Self::Asserted {
                receiver,
                method,
                when_true,
            } => PathRoot::Asserted {
                receiver: Box::new(receiver),
                method,
                when_true,
                at,
            },
            Self::AssertedArgument {
                of,
                callee,
                argument,
                name,
                when_true,
            } => PathRoot::AssertedArgument {
                of: Box::new(of),
                callee: Box::new(callee),
                argument,
                name,
                when_true,
                at,
            },
            Self::AssertedMember {
                of,
                receiver,
                method,
                property,
                when_true,
            } => PathRoot::AssertedMember {
                of: Box::new(of),
                receiver: Box::new(receiver),
                method,
                property,
                when_true,
                at,
            },
        }
    }
}

/// What a disjunction of `instanceof` proves, in either of the two ways PHP writes one.
///
/// `$x instanceof A || $x instanceof B` says so when it *holds*. Its De Morgan twin --
/// `!$x instanceof A && !$x instanceof B` -- says the same thing when it does **not**, and that is
/// the dominant shape in real code, because it is how an early-return guard with two alternatives is
/// written:
///
/// ```php
/// if (!$zero instanceof One && !$zero instanceof Two) {
///     return;
/// }
/// $zero->foo();
/// ```
///
/// One function rather than two, because they are one claim: the negation of a conjunction of
/// negations is the disjunction. Writing the second as its own collector would be the two-
/// constructors-of-one-rule shape this file already warns about, and the two would drift.
///
/// Every operand has to be one, in both spellings. A single operand that is something else --
/// `|| $other`, or `&& !$other` -- means the branch can be reached without any `instanceof` having
/// decided it, and then nothing is proved at all.
pub(crate) fn one_of_instanceof(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    joined_by: LogicalOp,
    negated: bool,
) -> Option<Proved> {
    let mut of = None;
    let mut classes = Vec::new();
    collect_instanceof(
        hir,
        condition,
        subject,
        joined_by,
        negated,
        &mut of,
        &mut classes,
    )?;
    // Two or more, because one is a plain `instanceof` and `Proved::Class` says more about it: what
    // the value is, rather than which alternatives are left.
    if classes.len() < 2 {
        return None;
    }
    Some(Proved::OneOfClasses { of: of?, classes })
}

/// Every leaf of a disjunction, when each is a claim about `subject`.
///
/// The general form of [`one_of_instanceof`], and it runs after that one rather than in place of
/// it: several `instanceof` are answered better by `OneOfClasses`, which asks which of the
/// declaration's alternatives survive rather than unioning what each operand narrows to.
///
/// Both spellings, for the reason the instanceof collector reads both: `A || B` holding and
/// `!A && !B` *not* holding are the same claim, and the second is how an early-return guard with
/// two alternatives is written.
///
/// **Every leaf has to answer.** An operand proving nothing about this value means the branch can
/// be reached without any of the others having decided it, so a union of the ones that did answer
/// would be narrower than the truth -- the rule `list_literal_element` states about entries, here
/// about alternatives.
pub(crate) fn either_of_claims(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    joined_by: LogicalOp,
    flags: Flags,
) -> Option<Proved> {
    // A disjunction read at the polarity that makes it one: `||` where the branch is taken, and
    // `&&` where it is not, which is the caller's `!carries`.
    let negated = matches!(joined_by, LogicalOp::And);
    let mut claims = Vec::new();
    collect_claims(
        hir,
        condition,
        subject,
        joined_by,
        negated,
        flags,
        &mut claims,
    )?;
    // Two or more: one operand is a plain guard, and every rule above this already reads those.
    if claims.len() < 2 {
        return None;
    }
    Some(Proved::EitherOf(claims))
}

/// A disjunction whose last operand rebinds the subject: `if ($r->passthru || $r =
/// self::inner($r))`.
///
/// Neither operand proves anything on its own, so [`either_of_claims`] declines -- and yet the
/// branch knows exactly what the value is. Either an operand before the assignment held, and the
/// value is what it was (or what that operand proved of it), or every one of them failed, the
/// assignment ran, and it is what the assignment's truth proves of what it wrote. Symfony's
/// `AsyncResponse` writes this to fall back to an inner response, and the `?self` it assigned was
/// reported as a possible null in the branch that only runs when it is not.
///
/// The same at the other polarity: `!A && !($r = ...)` failing, past a guard that leaves.
///
/// Only the last operand may write, and the ones before it may not: past a write the value is what
/// the write made of it, and an operand after one would be a claim about that, not about the value
/// the guard was written over.
pub(crate) fn kept_or_rebound(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    joined_by: LogicalOp,
    flags: Flags,
) -> Option<Proved> {
    let negated = matches!(joined_by, LogicalOp::And);
    let mut leaves = Vec::new();
    leaves_of(hir, condition, joined_by, &mut leaves);
    let (last, before) = leaves.split_last()?;
    if before.is_empty() || before.iter().any(|leaf| rebinds(hir, *leaf, subject)) {
        return None;
    }
    // Under its `!` too, which is how the same fallback is written as a guard that leaves:
    // `if (!$r->passthru && !$r = self::inner($r)) { return; }`.
    let mut written = *last;
    while let ExprData::Not { value, .. } = hir.expr(written) {
        written = *value;
    }
    let ExprData::Assign { target, .. } = hir.expr(written) else {
        return None;
    };
    if !subject.is(hir, *target) {
        return None;
    }
    let of = path_of(hir, *target)?;
    let mut claims: Vec<Proved> = before
        .iter()
        .map(|leaf| {
            proved_about(hir, *leaf, subject, !negated, flags)
                .unwrap_or_else(|| Proved::Unchanged { of: of.clone() })
        })
        .collect();
    claims.push(proved_about(hir, *last, subject, !negated, flags)?);
    Some(Proved::EitherOf(claims))
}

/// The operands of a tree joined by one operator, in written order.
fn leaves_of(hir: &FileHir, condition: ExprId, joined_by: LogicalOp, out: &mut Vec<ExprId>) {
    match hir.expr(condition) {
        ExprData::Logical {
            operator,
            left,
            right,
            ..
        } if *operator == joined_by => {
            leaves_of(hir, *left, joined_by, out);
            leaves_of(hir, *right, joined_by, out);
        }
        _ => out.push(condition),
    }
}

/// Walks the operator's own tree, asking each leaf what it proves about `subject`.
fn collect_claims(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    joined_by: LogicalOp,
    negated: bool,
    flags: Flags,
    out: &mut Vec<Proved>,
) -> Option<()> {
    if let ExprData::Logical {
        operator,
        left,
        right,
        ..
    } = hir.expr(condition)
        && *operator == joined_by
    {
        collect_claims(hir, *left, subject, joined_by, negated, flags, out)?;
        return collect_claims(hir, *right, subject, joined_by, negated, flags, out);
    }
    // `negated` is the `!A && !B` spelling: each leaf is read at the opposite polarity, which is
    // what turns the conjunction of negations back into the disjunction it means.
    out.push(proved_about(hir, condition, subject, !negated, flags)?);
    Some(())
}

/// Walks a tree joined by one operator, requiring every leaf to be an `instanceof` about `subject`.
///
/// `negated` says whether each leaf is written under a `!`, which is what makes this serve both
/// spellings above. It is not a per-leaf choice: a tree mixing `!$x instanceof A` with a bare
/// `$x instanceof B` under `&&` says something this cannot express, so a leaf of the wrong shape
/// declines the whole thing.
fn collect_instanceof(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    joined_by: LogicalOp,
    negated: bool,
    of: &mut Option<ValuePath>,
    classes: &mut Vec<ClassTarget>,
) -> Option<()> {
    match hir.expr(condition) {
        ExprData::Logical {
            operator,
            left,
            right,
            ..
        } if *operator == joined_by => {
            collect_instanceof(hir, *left, subject, joined_by, negated, of, classes)?;
            collect_instanceof(hir, *right, subject, joined_by, negated, of, classes)
        }
        // `!$x instanceof A` parses as `!($x instanceof A)`, because `instanceof` binds tighter.
        ExprData::Not { value, .. } if negated => {
            let ExprData::Instanceof { value, class, .. } = hir.expr(*value) else {
                return None;
            };
            collect_one(hir, *value, *class, subject, of, classes)
        }
        ExprData::Instanceof { value, class, .. } if !negated => {
            collect_one(hir, *value, *class, subject, of, classes)
        }
        _ => None,
    }
}

/// One `instanceof` leaf, recorded when it is about the subject and refused when it is not.
fn collect_one(
    hir: &FileHir,
    value: ExprId,
    class: ClassTarget,
    subject: Subject<'_>,
    of: &mut Option<ValuePath>,
    classes: &mut Vec<ClassTarget>,
) -> Option<()> {
    if !subject.wrote(hir, value) {
        return None;
    }
    if of.is_none() {
        *of = path_of(hir, value);
    }
    classes.push(class);
    Some(())
}

/// What a test that names no single kind proves when it holds.
///
/// All three are false for null. What separates them is `false`, and the answer is per predicate
/// rather than per group: `is_numeric(FALSE)` and `is_countable(FALSE)` are both false, so the
/// sentinel is gone -- and `is_scalar(FALSE)` is **true**, because a bool is a scalar, so it is not.
/// The three were one answer here, and `array_search($id, $keys)` under `if (is_numeric($index))`
/// kept a `false` the guard had ruled out.
///
/// None of them is a truthiness test -- `is_numeric('0')` is true and `'0'` is falsy -- which is
/// what [`Refused::TheSentinels`] exists to say and what reading them as `if ($x)` would get wrong.
///
/// What each proves beyond the sentinels is a union this vocabulary has no word for, so it is
/// carried as the kinds it rules out -- a filter over what the declaration listed, never a claim of
/// its own. `is_numeric($callback)` on Laravel's `callable|int|null` is the int, because no
/// callable is numeric: a function's name cannot start with a digit, and the other two spellings
/// of one are an array and an object. A kind is listed only where *no* value of it passes:
/// `is_scalar` keeps `callable`, since `'strlen'` is both, and `is_countable` keeps it too, since
/// `[$object, 'method']` is both.
///
/// Three, and not a longer list of everything that happens to reject null: a test whose useful half
/// names one kind belongs in [`type_predicate`] instead, where it says more. And a length tested for
/// its truth, which rules out the empty string the way `strlen($s) > 0` does, and the two member
/// tests, whose first argument PHP refuses unless it is an object or a string.
///
/// Every one of them is about its *first* argument, whatever follows it: `mb_strlen($s, 'UTF-8')`
/// measures `$s`, and `method_exists($x, 'm')` asks of `$x`.
pub(crate) struct RulesOut {
    pub(crate) refused: Refused,
    pub(crate) kinds: &'static [phrost_model::BuiltinTy],
}

impl RulesOut {
    pub(crate) fn of(written: &str) -> Option<Self> {
        use phrost_model::BuiltinTy::{
            Array, Bool, Callable, Float, Int, Iterable, Object, Resource, String,
        };

        Some(
            match written
                .trim_start_matches('\\')
                .to_ascii_lowercase()
                .as_str()
            {
                // And not `''`, which spells no number: a string that passes holds something.
                "is_numeric" => Self {
                    refused: Refused::TheEmptyString,
                    kinds: &[Object, Array, Iterable, Callable, Bool, Resource],
                },
                // A length that is not zero, read as the truth it is in `if (strlen($s))`. Null and
                // `false` measure nothing and `''` is the one string that does; an array is a
                // `TypeError`, so no array gets past.
                "strlen" | "mb_strlen" => Self {
                    refused: Refused::TheEmptyString,
                    kinds: &[Array],
                },
                "is_scalar" => Self {
                    refused: Refused::NullOnly,
                    kinds: &[Object, Array, Iterable, Resource],
                },
                "is_countable" => Self {
                    refused: Refused::TheSentinels,
                    kinds: &[String, Int, Float, Bool, Resource],
                },
                // About the first argument, which must be an object or a class's name: anything
                // else is a `TypeError` -- null, `false`, an int, a float, an array, a resource, as
                // PHP 8.5 answers each -- and `''` names no class, so it answers `false`. What
                // passes is an object or a string that holds something. `method_exists($model,
                // 'children') ? $model->children() : []` on a `?Model` is how a template asks
                // before it calls.
                "method_exists" | "property_exists" => Self {
                    refused: Refused::TheEmptyString,
                    kinds: &[Int, Float, Bool, Array, Resource],
                },
                _ => return None,
            },
        )
    }
}
