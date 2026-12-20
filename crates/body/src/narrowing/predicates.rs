//! Claims read out of type predicates, class tests, key and element tests and assertion calls.

use super::*;

/// The kind of value a PHP type predicate tests for: the ones that name a single type and nothing
/// else. A test whose truth spans several is [`RulesOut`]'s.
pub fn type_predicate(written: &str) -> Option<phrost_model::BuiltinTy> {
    use phrost_model::BuiltinTy;

    // Written `\is_string` as often as not, and PHP compares function names without regard to case.
    let name = written.trim_start_matches('\\').to_ascii_lowercase();
    Some(match name.as_str() {
        "is_string" => BuiltinTy::String,
        "is_int" | "is_integer" | "is_long" => BuiltinTy::Int,
        "is_float" | "is_double" => BuiltinTy::Float,
        "is_bool" => BuiltinTy::Bool,
        "is_array" => BuiltinTy::Array,
        "is_object" => BuiltinTy::Object,
        "is_callable" => BuiltinTy::Callable,
        "is_iterable" => BuiltinTy::Iterable,
        "is_null" => BuiltinTy::Null,
        // Added with the kind itself: a type nothing can guard is a type that reports every
        // guarded use, which is how a precision gain turns into noise.
        "is_resource" => BuiltinTy::Resource,
        _ => return None,
    })
}

/// An argument as the expression it passes, looking through the wrapper a named or spread
/// argument gets.
///
/// `None` for a spread: `f(...$rest)` passes however many arguments are in `$rest`, and none of
/// them is the one written at this position.
pub(crate) fn positional_argument(hir: &FileHir, argument: ExprId) -> Option<ExprId> {
    match hir.expr(argument) {
        ExprData::Argument {
            value,
            spread: false,
            ..
        } => Some(*value),
        ExprData::Argument { .. } => None,
        _ => Some(argument),
    }
}

/// The argument a call fills exactly when it answers truthy, when that argument is `subject`.
///
/// `preg_match($pattern, $s, $m)` answers `1` and fills `$m` with the match, or answers `0` or
/// `false` and leaves it `[]` -- so whether the call was truthy and whether `$m` is are one
/// question, and a guard on the call is a guard on `$m`. Lowering records which calls write back
/// that way (`ExprData::FunctionCall::written_back`), and the shape it wrote has `[0]` in every
/// match, so the empty array is the only falsy value the variable can hold.
pub(crate) fn filled_when_truthy(
    hir: &FileHir,
    call: ExprId,
    subject: Subject<'_>,
) -> Option<ValuePath> {
    // `(bool) preg_match(...)` keeps its truth, and is how a call answering `0|1|false` is often
    // stored in a flag: `$is_chunked = (bool) preg_match(...); if (!$is_chunked) { return; }`.
    if let ExprData::Cast {
        to: phrost_model::BuiltinTy::Bool,
        value,
        ..
    } = hir.expr(call)
    {
        return filled_when_truthy(hir, *value, subject);
    }
    let ExprData::FunctionCall {
        args,
        written_back: Some((at, _)),
        ..
    } = hir.expr(call)
    else {
        return None;
    };
    let argument = *hir.expr_list(*args).get(usize::from(*at))?;
    let filled = positional_argument(hir, argument)?;
    if !subject.wrote(hir, filled) {
        return None;
    }
    // What the call left, rather than the name: a guard resolves its claim where its condition
    // starts, and `if (!preg_match($p, $s, $m))` starts at the `!`, before the call -- where the
    // name still holds whatever `$m = [];` above put there.
    Some(ValuePath::of(PathRoot::ByReference {
        subject: Box::new(path_of(hir, filled)?),
        at: hir.expr(call).range().start(),
    }))
}

/// Whether `call` is one lowering knows fills `subject` by reference -- see
/// `ExprData::FunctionCall::written_back`.
pub(crate) fn fills(hir: &FileHir, call: ExprId, subject: &ValuePath) -> bool {
    let ExprData::FunctionCall {
        args,
        written_back: Some((at, _)),
        ..
    } = hir.expr(call)
    else {
        return false;
    };
    hir.expr_list(*args)
        .get(usize::from(*at))
        .and_then(|&argument| positional_argument(hir, argument))
        .and_then(|filled| path_of(hir, filled))
        .is_some_and(|filled| crate::path::same_slot(&filled, subject))
}

/// What a test of truth proves about a value, on the branch `positive` selects -- the claim
/// `if ($m)` makes, reached from a test that is not written as one.
pub(crate) fn truthiness_of(of: ValuePath, positive: bool) -> Proved {
    match positive {
        true => Proved::NotNull {
            of,
            refused: Refused::EveryFalsy,
        },
        false => Proved::Null {
            of,
            strictly: false,
        },
    }
}

/// `preg_match(...) === 1`, `> 0`, `!== false` and the rest: a call [`filled_when_truthy`] fills,
/// compared with a literal.
///
/// The call answers `0`, `1` or `false`, so each comparison splits those three, and a branch
/// proves something only when every answer it admits is on one side of truth: `=== 1` proves the
/// match on its true branch and its absence on the other, while `!== false` admits both `0` and
/// `1` and proves nothing on either.
pub(crate) fn filled_by_a_compared_call(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Option<Proved>> {
    let (of, operator, literal) = match filled_when_truthy(hir, left, subject) {
        Some(of) => (of, operator, right),
        None => (
            filled_when_truthy(hir, right, subject)?,
            operator.mirrored(),
            left,
        ),
    };
    let against = match hir.expr(literal) {
        ExprData::Literal {
            kind: LiteralKind::Int,
            int: Some(int),
            ..
        } => Answer::Int(*int),
        ExprData::Literal {
            kind: LiteralKind::True,
            ..
        } => Answer::Bool(true),
        ExprData::Literal {
            kind: LiteralKind::False,
            ..
        } => Answer::Bool(false),
        _ => return Some(None),
    };
    Some(Answer::settled(of, |answer| {
        answer.compares(operator, against) == positive
    }))
}

/// The array `count($x)` or `sizeof($x)` counts, when `call` is one and the array is `subject`.
///
/// By the name as written, as lowering reads `count($x) === 0`: PHP falls back to the global
/// function for an unqualified call. One positional argument, since `COUNT_RECURSIVE` counts
/// something else.
pub(crate) fn counted_subject(
    hir: &FileHir,
    call: ExprId,
    subject: Subject<'_>,
) -> Option<ValuePath> {
    let ExprData::FunctionCall { name, args, .. } = hir.expr(call) else {
        return None;
    };
    let called = hir.name_ref(*name).path.as_str();
    if !called.eq_ignore_ascii_case("count") && !called.eq_ignore_ascii_case("sizeof") {
        return None;
    }
    let [only] = hir.expr_list(*args) else {
        return None;
    };
    let counted = positional_argument(hir, *only)?;
    if !subject.wrote(hir, counted) {
        return None;
    }
    path_of(hir, counted)
}

/// `count($m) !== 3`, `count($m) >= 2` and the rest, against any integer: which side of empty the
/// array is on, where the comparison settles it.
///
/// Lowering already reads a comparison with zero as an emptiness test. Against any other number a
/// branch proves the array holds something when no count it admits is zero -- `count($m) === 3`
/// on its true branch, and `count($m) !== 3` on its false one, which is how a parser that bails
/// on the wrong number of groups writes it -- and proves nothing when zero is among them.
pub(crate) fn a_compared_count(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Option<Proved>> {
    let (of, operator, literal) = match counted_subject(hir, left, subject) {
        Some(of) => (of, operator, right),
        None => (
            counted_subject(hir, right, subject)?,
            operator.mirrored(),
            left,
        ),
    };
    let ExprData::Literal {
        kind: LiteralKind::Int,
        int: Some(against),
        ..
    } = hir.expr(literal)
    else {
        return Some(None);
    };
    // Zero, and every count up to one past the literal, which is every distinct answer an integer
    // comparison against it can give.
    let most = (*against).clamp(0, 64) + 1;
    let against = Answer::Int(*against);
    let admits = |count: i32| Answer::Int(count).compares(operator, against) == positive;
    let zero = admits(0);
    let some = (1..=most).any(admits);
    Some(match (zero, some) {
        (false, true) => Some(truthiness_of(of, true)),
        (true, false) => Some(truthiness_of(of, false)),
        _ => None,
    })
}

/// `$valid = preg_match($p, $s, $m); if (1 !== $valid) { return; }`: the answer written down and
/// compared later, read as the call compared where it stands.
///
/// Only a flag every path to the guard wrote with the call -- asked at both polarities and agreeing,
/// so that a `$valid = false;` an earlier branch left does not drop out of one of them -- and only
/// where the subject was not written again since, as for any flag.
pub(crate) fn compared_flag(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
) -> Option<Option<Proved>> {
    let written_call = |side: ExprId| {
        let ExprData::Variable { name, .. } = hir.expr(side) else {
            return None;
        };
        let flags = flags.spend()?;
        let truthy = flags.written(hir, name.as_str(), true)?;
        let falsy = flags.written(hir, name.as_str(), false)?;
        if truthy.value != falsy.value
            || filled_when_truthy(hir, truthy.value, subject).is_none()
            || flags.rewritten(hir, subject, truthy.end)
        {
            return None;
        }
        Some(truthy.value)
    };
    match written_call(left) {
        Some(call) => filled_by_a_compared_call(hir, operator, call, right, subject, positive),
        None => {
            filled_by_a_compared_call(hir, operator, left, written_call(right)?, subject, positive)
        }
    }
}

/// One of the answers a call compared in [`filled_by_a_compared_call`] can give, or the literal it
/// is compared with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Int(i32),
    Bool(bool),
}

impl Answer {
    /// What a test of a `0|1|false` answer proves about what the call filled: filled when every
    /// answer it admits is truthy, untouched when every one is falsy, and nothing when they differ.
    pub(crate) fn settled(of: ValuePath, admits: impl Fn(Self) -> bool) -> Option<Proved> {
        let admitted: Vec<bool> = [Self::Int(0), Self::Int(1), Self::Bool(false)]
            .into_iter()
            .filter(|&answer| admits(answer))
            .map(Self::truthy)
            .collect();
        match admitted.as_slice() {
            [] => None,
            all if all.iter().all(|&truthy| truthy) => Some(truthiness_of(of, true)),
            all if all.iter().all(|&truthy| !truthy) => Some(truthiness_of(of, false)),
            _ => None,
        }
    }

    fn truthy(self) -> bool {
        match self {
            Self::Int(int) => int != 0,
            Self::Bool(value) => value,
        }
    }

    /// PHP's comparison of two of these. Loosely a bool compares by truth and an integer by value;
    /// strictly the kinds must match first.
    fn compares(self, operator: phrost_hir::body::CompareOp, other: Self) -> bool {
        use phrost_hir::body::CompareOp;
        let loose = |a: Self, b: Self| match (a, b) {
            (Self::Int(a), Self::Int(b)) => a.cmp(&b),
            _ => a.truthy().cmp(&b.truthy()),
        };
        match operator {
            CompareOp::Identical => self == other,
            CompareOp::NotIdentical => self != other,
            CompareOp::Equal => loose(self, other).is_eq(),
            CompareOp::NotEqual => loose(self, other).is_ne(),
            CompareOp::Less => loose(self, other).is_lt(),
            CompareOp::LessOrEqual => loose(self, other).is_le(),
            CompareOp::Greater => loose(self, other).is_gt(),
            CompareOp::GreaterOrEqual => loose(self, other).is_ge(),
        }
    }
}

/// `in_array($x, [<values none of which is an object>], true)`, strict membership against a
/// haystack the file wrote as scalars and class constants.
///
/// A discriminator exactly like `is_string` is, and read the same way: proving the value is *not*
/// one of the haystack's kind is the useful half, and it is what turns `if (in_array($val, [...],
/// true)) { return; } $val->` from nothing into whichever class-typed alternative a declared union
/// left. `BuiltinTy::Object` rather than the haystack's own scalar kind, because nothing here
/// resolves what a class constant's value actually is -- that is a type-table question this crate
/// does not have an answer for -- and "none of these is an object" is the one fact the syntax
/// alone already settles.
///
/// Strict only. PHP's loose `in_array` can equate an `int` with a numeric string, and reading that
/// as "not an object" either way would be the ordinary loose-comparison trap `FalseTest` above
/// already refuses.
/// An `is_a` or `is_subclass_of` call, read once for every reader: the narrowing and the check that
/// a value which cannot be an object makes the test always false.
#[derive(Clone, Copy, Debug)]
pub struct ClassTestCall {
    /// The value tested.
    pub value: ExprId,
    /// The class argument as written.
    pub class: ExprId,
    /// `is_subclass_of`, false for the class itself.
    pub subclass_only: bool,
    /// Whether a class *name* passes as well as an instance. PHP's own defaults, and they are
    /// opposites: `is_a` refuses a name unless told `true`, `is_subclass_of` accepts one unless
    /// told a literal `false`. A third argument that is not a literal is read as admitting one.
    pub admits_a_name: bool,
}

/// The call, when `name` is `is_a` or `is_subclass_of` with two or three positional arguments.
pub fn class_test_call(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
) -> Option<ClassTestCall> {
    let written = hir.name_ref(name).path.as_str().trim_start_matches('\\');
    let subclass_only = if written.eq_ignore_ascii_case("is_a") {
        false
    } else if written.eq_ignore_ascii_case("is_subclass_of") {
        true
    } else {
        return None;
    };
    let (value, class, admits_a_name) = match hir.expr_list(args) {
        [value, class] => (value, class, subclass_only),
        [value, class, allow] => (value, class, !written_false(hir, *allow)),
        _ => return None,
    };
    Some(ClassTestCall {
        value: positional_argument(hir, *value)?,
        class: positional_argument(hir, *class)?,
        subclass_only,
        admits_a_name,
    })
}

/// `is_a($x, Foo::class)` and `is_subclass_of($x, Foo::class)` -- `instanceof` written as a call.
///
/// The same claim and the same vocabulary, reached through a name instead of an operator, which is
/// how a class is tested when the class comes from a variable or a constant rather than being
/// spelled in the source. `ClassTarget` travels straight out of the `::class` the call names, so
/// `self::class` and `static::class` resolve where they are written exactly as `instanceof self`
/// does.
///
/// Three refusals, and each is a case where the call says less than the operator:
///
/// - **A subject that may be a class name.** Both functions take `object|string`, and the third
///   parameter is what decides which -- but they *default it differently*: `is_a` refuses a string
///   unless told to accept one, and `is_subclass_of` accepts one unless told not to. So
///   `is_subclass_of($className, Foo::class)` is the ordinary way to check a `class-string` before
///   `$className::make()`, and reading it as "this value is a `Foo`" reports three correct lines on
///   one real checkout. The rule is the same for both and the default is not: a string is admitted
///   unless a literal `false` is written at the third position. Where one may arrive the claim is
///   marked `names` -- an instance, or a `class-string` of the class -- and the type decides which
///   of its operands is which; the negative then proves nothing, since a string naming something
///   else was never ruled in or out by the class.
/// - **`is_subclass_of` being false.** It is false for `Foo` itself, so the negative rules nothing
///   out: `!is_subclass_of($x, Foo::class)` leaves `Foo` and everything unrelated at once.
/// - **A class named by anything but `::class`.** `is_a($x, $className)` and `is_a($x, 'Foo')` name
///   a class this layer cannot resolve to a declaration -- the first is a value and the second a
///   string nothing anchors -- and inventing one is the fallback this project refuses.
pub(crate) fn class_test(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    let ClassTestCall {
        value: tested,
        class,
        subclass_only,
        admits_a_name: allows_a_string,
    } = class_test_call(hir, name, args)?;
    if !subject.wrote(hir, tested) {
        return None;
    }
    let of = path_of(hir, tested)?;
    let named = class;
    let ExprData::ClassConstAccess {
        class: target,
        name: Some(constant),
        ..
    } = hir.expr(named)
    else {
        return None;
    };
    if !constant.as_str().eq_ignore_ascii_case("class") {
        return None;
    }
    match (positive, subclass_only) {
        (true, _) => Some(Proved::Class {
            of,
            class: *target,
            names: allows_a_string,
        }),
        (false, true) => None,
        // Not an instance -- but a class name may still have been one of its subclasses, and a
        // type that held both kinds keeps the string.
        (false, false) if allows_a_string => None,
        (false, false) => Some(Proved::NotClass {
            of,
            class: *target,
            exactly: false,
        }),
    }
}

/// `$x::class === Foo::class` and `get_class($x) === Foo::class`: the value's own class, compared
/// with one written out.
///
/// The side that holds is an `instanceof` -- the class is that one exactly, which is more than an
/// `instanceof` says and nothing a reader of one needs. The other side rules out `Foo` alone and
/// not what extends it, so it is a [`Proved::NotClass`] marked `exactly`.
///
/// Loose equality reads the same, because two class names are strings that are not numbers. A
/// class held in anything but `::class` -- a string, a variable -- is refused for the reason
/// [`class_test`] gives.
pub(crate) fn exact_class_comparison(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
) -> Option<impl FnOnce(bool) -> Option<Proved>> {
    use phrost_hir::body::CompareOp;

    let holds_when = match operator {
        CompareOp::Identical | CompareOp::Equal => true,
        CompareOp::NotIdentical | CompareOp::NotEqual => false,
        _ => return None,
    };
    let (value, class) = [(left, right), (right, left)]
        .into_iter()
        .find_map(|(value, class)| Some((class_of_value(hir, value)?, named_class(hir, class)?)))?;
    if !subject.wrote(hir, value) {
        return None;
    }
    let of = path_of(hir, value)?;
    Some(move |positive: bool| {
        Some(match positive == holds_when {
            true => Proved::Class {
                of,
                class,
                names: false,
            },
            false => Proved::NotClass {
                of,
                class,
                exactly: true,
            },
        })
    })
}

/// `gettype($x) === 'integer'` and `switch (gettype($x)) { case 'integer': }`: the value's kind,
/// compared with the name `gettype()` gives it.
///
/// Loose equality reads the same: both sides are strings and none of the nine names is numeric.
/// Which kind the literal names is the view's to read, since a body holds no literal's text.
pub(crate) fn type_name_comparison(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
) -> Option<impl FnOnce(bool) -> Option<Proved>> {
    use phrost_hir::body::CompareOp;

    let holds_when = match operator {
        CompareOp::Identical | CompareOp::Equal => true,
        CompareOp::NotIdentical | CompareOp::NotEqual => false,
        _ => return None,
    };
    let (value, literal) =
        [(left, right), (right, left)]
            .into_iter()
            .find_map(|(value, literal)| {
                let ExprData::Literal {
                    kind: phrost_hir::body::LiteralKind::String,
                    ..
                } = hir.expr(literal)
                else {
                    return None;
                };
                Some((type_name_of(hir, value)?, literal))
            })?;
    if !subject.wrote(hir, value) {
        return None;
    }
    let of = path_of(hir, value)?;
    Some(move |positive: bool| {
        Some(Proved::TypeName {
            of,
            literal,
            holds: positive == holds_when,
        })
    })
}

/// The value whose kind `gettype($x)` names.
fn type_name_of(hir: &FileHir, expr: ExprId) -> Option<ExprId> {
    let ExprData::FunctionCall { name, args, .. } = hir.expr(expr) else {
        return None;
    };
    if !hir
        .name_ref(*name)
        .path
        .as_str()
        .trim_start_matches('\\')
        .eq_ignore_ascii_case("gettype")
    {
        return None;
    }
    let [only] = hir.expr_list(*args) else {
        return None;
    };
    positional_argument(hir, *only)
}

/// The value whose class an expression reads: `$x` in `$x::class` and in `get_class($x)`.
fn class_of_value(hir: &FileHir, expr: ExprId) -> Option<ExprId> {
    match hir.expr(expr) {
        ExprData::ClassConstAccess {
            class: ClassTarget::Expr(value),
            name: Some(constant),
            ..
        } if constant.as_str().eq_ignore_ascii_case("class") => Some(*value),
        ExprData::FunctionCall { name, args, .. }
            if hir
                .name_ref(*name)
                .path
                .as_str()
                .trim_start_matches('\\')
                .eq_ignore_ascii_case("get_class") =>
        {
            let [only] = hir.expr_list(*args) else {
                return None;
            };
            positional_argument(hir, *only)
        }
        _ => None,
    }
}

/// The class a `Foo::class` names, where the expression is one and the class is written rather than
/// held in a value.
fn named_class(hir: &FileHir, expr: ExprId) -> Option<ClassTarget> {
    match hir.expr(expr) {
        ExprData::ClassConstAccess {
            class,
            name: Some(constant),
            ..
        } if constant.as_str().eq_ignore_ascii_case("class")
            && !matches!(class, ClassTarget::Expr(_)) =>
        {
            Some(*class)
        }
        _ => None,
    }
}

/// `array_key_exists($key, $map)`, and its alias `key_exists`, on the side that held.
pub(crate) fn key_test(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    let called = hir.name_ref(name).path.as_str().trim_start_matches('\\');
    if !positive
        || !(called.eq_ignore_ascii_case("array_key_exists")
            || called.eq_ignore_ascii_case("key_exists"))
    {
        return None;
    }
    let [key, container] = hir.expr_list(args) else {
        return None;
    };
    let key = positional_argument(hir, *key)?;
    if !subject.wrote(hir, key) {
        return None;
    }
    Some(Proved::KeyOf {
        of: path_of(hir, key)?,
        container: path_of(hir, positional_argument(hir, *container)?)?,
    })
}

/// Whether an argument is the keyword `false`, written out.
///
/// The literal and nothing else: a constant or a variable holding `false` says the same thing at
/// runtime and nothing this layer can read, and a test that is only sometimes right about which of
/// two subjects it has is worse here than one that declines.
fn written_false(hir: &FileHir, argument: ExprId) -> bool {
    positional_argument(hir, argument).is_some_and(|value| {
        matches!(
            hir.expr(value),
            ExprData::Literal {
                kind: LiteralKind::False,
                ..
            }
        )
    })
}

/// The needle and the haystack of an `in_array` call made strict by a literal `true`.
///
/// The one reading both membership claims go through, so that what counts as strict is decided
/// once: PHP's loose comparison equates `0` with `'a'` before PHP 8 and `'1'` with `1` still, so a
/// loose search proves nothing about what the needle *is*, and a flag held in a variable says
/// nothing this layer can read.
pub(crate) fn strict_in_array(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
) -> Option<(ExprId, ExprId)> {
    if !hir
        .name_ref(name)
        .path
        .as_str()
        .trim_start_matches('\\')
        .eq_ignore_ascii_case("in_array")
    {
        return None;
    }
    let [needle, haystack, strict] = hir.expr_list(args) else {
        return None;
    };
    let strict = positional_argument(hir, *strict)?;
    if !matches!(
        hir.expr(strict),
        ExprData::Literal {
            kind: LiteralKind::True,
            ..
        }
    ) {
        return None;
    }
    Some((
        positional_argument(hir, *needle)?,
        positional_argument(hir, *haystack)?,
    ))
}

/// `in_array($x, $list, true)` that held: the needle is one of the haystack's elements.
///
/// The membership twin of [`key_test`], and read the same way -- the claim names a second value,
/// and what the needle then is depends on that value's declaration, which is the type layer's to
/// read. See [`PathRoot::ElementOf`](crate::PathRoot::ElementOf).
///
/// Only the side that held. A needle found nowhere in the list may be of any type at all, including
/// the elements' own: `in_array($user, $admins, true)` failing leaves a `User` that is simply not an
/// admin. And only strict, for the reason [`strict_in_array`] gives.
///
/// A haystack written as a literal of scalars is read here too where the needle was found, since its
/// elements are the narrower claim -- `in_array($status, ['draft', 'published'], true)` leaves a
/// string that holds something, and one of two enum cases leaves the enum. Where it was not found,
/// [`in_array_of_non_objects`] answers.
pub(crate) fn element_test(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    if !positive {
        return None;
    }
    let (needle, haystack) = strict_in_array(hir, name, args)?;
    if !subject.wrote(hir, needle) {
        return None;
    }
    Some(Proved::ElementOf {
        of: path_of(hir, needle)?,
        container: path_of(hir, haystack)?,
    })
}

/// `str_starts_with($x, '$')` that held: `$x` holds at least what its needle does, since it holds
/// the needle. `str_ends_with` and `str_contains` the same.
///
/// Only a needle written as a literal, which the reader can read; and only the side that held -- a
/// string that does not start with `'$'` may be anything, the empty one included.
pub(crate) fn needle_test(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    if !positive {
        return None;
    }
    let written = hir.name_ref(name).path.as_str().trim_start_matches('\\');
    if !["str_starts_with", "str_ends_with", "str_contains"]
        .iter()
        .any(|function| written.eq_ignore_ascii_case(function))
    {
        return None;
    }
    let [haystack, needle] = hir.expr_list(args) else {
        return None;
    };
    let haystack = positional_argument(hir, *haystack)?;
    let needle = positional_argument(hir, *needle)?;
    if !subject.wrote(hir, haystack)
        || !matches!(
            hir.expr(needle),
            ExprData::Literal {
                kind: LiteralKind::String,
                ..
            }
        )
    {
        return None;
    }
    Some(Proved::NotEmptyString {
        of: path_of(hir, haystack)?,
        like: Some(needle),
    })
}

/// A loose `in_array($x, ['a', 'b'])` that held, read for what it proves about a string `$x`: that
/// it holds what the haystack's strings do, since PHP 8 compares two strings loosely as strings
/// unless both spell numbers -- and no number is spelled by `''`.
///
/// Only a haystack written as string literals, which the reader judges by their text -- whether any
/// spells a number, which would let a `'0'` through. Nothing about any other kind of needle: `true`
/// is loosely equal to every non-empty string, and that alternative is left as it was.
pub(crate) fn loose_in_strings(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    if !positive
        || !hir
            .name_ref(name)
            .path
            .as_str()
            .trim_start_matches('\\')
            .eq_ignore_ascii_case("in_array")
    {
        return None;
    }
    let (needle, haystack) = match hir.expr_list(args) {
        [needle, haystack] => (*needle, *haystack),
        [needle, haystack, strict] if written_false(hir, *strict) => (*needle, *haystack),
        _ => return None,
    };
    let (needle, haystack) = (
        positional_argument(hir, needle)?,
        positional_argument(hir, haystack)?,
    );
    let ExprData::ArrayLiteral { elements, .. } = hir.expr(haystack) else {
        return None;
    };
    let elements = hir.expr_list(*elements);
    if !subject.wrote(hir, needle)
        || elements.is_empty()
        || !elements.iter().all(|&element| {
            matches!(
                hir.expr(element),
                ExprData::Literal {
                    kind: LiteralKind::String,
                    ..
                }
            )
        })
    {
        return None;
    }
    Some(Proved::NotEmptyString {
        of: path_of(hir, needle)?,
        like: Some(haystack),
    })
}

pub(crate) fn in_array_of_non_objects(
    hir: &FileHir,
    name: phrost_hir::NameRefId,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    // The side that held is [`element_test`]'s, which reads the literal's elements.
    if positive {
        return None;
    }
    let (needle, haystack) = strict_in_array(hir, name, args)?;
    if !subject.wrote(hir, needle) {
        return None;
    }
    let ExprData::ArrayLiteral { elements, .. } = hir.expr(haystack) else {
        return None;
    };
    let elements = hir.expr_list(*elements);
    if elements.is_empty()
        || !elements.iter().all(|&element| {
            matches!(
                hir.expr(element),
                ExprData::Literal { .. } | ExprData::ClassConstAccess { .. }
            )
        })
    {
        return None;
    }
    Some(Proved::Kind {
        of: path_of(hir, needle)?,
        kind: phrost_model::BuiltinTy::Object,
        holds: !positive,
        // A filter and never a claim of its own: the branch this reads for is the one where the
        // needle was *not* one of the haystack's values, and a value that is none of two strings is
        // not thereby an object. What it can do is remove the alternatives of a declared union that
        // are not objects, which is the whole of what this rule was written for.
        settled: false,
        value: None,
    })
}

/// The guard's own subject, found among the arguments of a call that is not about it directly.
///
/// `Validator::isUser($x)` and `$validator->isUser($x)` are the same shape from here: neither call
/// is *on* `$x`, so what may prove something about it is one of the arguments -- and this is the
/// position search [`Proved::AssertedArgument`] needs, shared because a static call and an
/// instance call pass their arguments the same way. Not asked of a free function: see
/// [`PathRoot::AssertedArgument`](crate::PathRoot::AssertedArgument) for why that one costs more
/// than it is worth.
///
/// The first match, not every match: `f($x, $x)` writes the same value twice, and this layer has
/// no way to tell which position a tag meant -- so picking either risks answering for the wrong
/// one on the rare call that differs by position rather than by value. In practice a value is
/// passed once.
pub(crate) fn asserted_argument_of(
    hir: &FileHir,
    callee: Callee,
    args: lspkit_arena::IdSlice<ExprId>,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    for (argument, &passed) in hir.expr_list(args).iter().enumerate() {
        let (name, value) = match hir.expr(passed) {
            // A spread passes an unknown number of values at unknown positions -- `f(...$xs)` --
            // so nothing here can name which one `$x` is, even when `$x` is inside `$xs`.
            ExprData::Argument { spread: true, .. } => continue,
            ExprData::Argument { name, value, .. } => (name.clone(), *value),
            _ => (None, passed),
        };
        if !subject.wrote(hir, value) {
            continue;
        }
        return Some(Proved::AssertedArgument {
            of: path_of(hir, value)?,
            callee,
            argument,
            name,
            when_true: positive,
        });
    }
    None
}

/// The guard's subject as a member of the receiver a method in the guard was called on.
///
/// `if ($result->hasException()) { $result->exception->getMessage(); }` -- the call is on
/// `$result` and the subject is one step past it, a property or a method's answer. What the call
/// proves about it is written on the method, so this names the call and the reader looks the tag
/// up -- and only for a method name some declaration carries such a tag on, because the shape is
/// written all the time and the tag nearly never.
pub(crate) fn asserted_member_of(
    hir: &FileHir,
    receiver: ExprId,
    method: &phrost_model::Name,
    property: bool,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
) -> Option<Proved> {
    let Subject::Expression(path) = subject else {
        return None;
    };
    let (last, through) = path.steps.split_last()?;
    if !matches!(
        last,
        crate::PathStep::Property(_) | crate::PathStep::MethodReturn { .. }
    ) || !flags.asserts_member(method.as_str())
    {
        return None;
    }
    let called_on = path_of(hir, receiver)?;
    (called_on.root == path.root && called_on.steps.as_slice() == through).then(|| {
        Proved::AssertedMember {
            of: path.clone(),
            receiver: called_on,
            method: method.clone(),
            property,
            when_true: positive,
        }
    })
}

/// What `condition` proves about `subject`, under `positive`.
pub(crate) fn proved_about(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
) -> Option<Proved> {
    let direct = proved_directly(hir, condition, subject, positive, flags);
    let chain = through_a_nullsafe_chain(hir, condition, subject, positive);
    // Composed rather than ranked, for the reason [`Proved::and_also`] gives at length: one
    // condition can prove two things about one value, and `if ($request?->isReady())` proves both
    // of them -- the receiver is there, and whatever the method's own contract says about it. The
    // arm that reads the contract matches first, so ranking would have kept the half that needs a
    // tag and dropped the half that needs nothing.
    match (direct, chain) {
        (Some(direct), Some(chain)) => Some(direct.and_also(chain, flags.at)),
        (found, None) | (None, found) => found,
    }
}
