//! Claims read out of comparisons: `===` against null or a constant, nullsafe chains and `??`.

use super::*;

impl crate::facts::Guard {
    /// What this guard proves about `subject` on the branch `positive` selects: its condition read
    /// as a test, or -- for a `switch` arm -- its condition compared with the arm's value.
    pub(crate) fn proves(
        &self,
        hir: &FileHir,
        subject: Subject<'_>,
        positive: bool,
        flags: Flags<'_>,
    ) -> Option<Proved> {
        match self.against {
            None => proved_about(hir, self.condition, subject, positive, flags),
            Some(value) => proved_by_comparison(
                hir,
                phrost_hir::body::CompareOp::Equal,
                self.condition,
                value,
                subject,
                positive,
            ),
        }
    }
}

/// What `left <operator> right` proves about `subject` on the branch `positive` selects.
///
/// Apart from [`proved_directly`] because a `switch` compares too, with no comparison written: `case
/// Foo::class:` under `switch ($x::class)` is `$x::class == Foo::class`, and the guard carries the
/// two sides rather than an expression that does not exist.
pub(crate) fn proved_by_comparison(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    use phrost_hir::body::CompareOp;
    if let Some(proved) = exact_class_comparison(hir, operator, left, right, subject) {
        return proved(positive);
    }
    if let Some(proved) = type_name_comparison(hir, operator, left, right, subject) {
        return proved(positive);
    }
    // Each of these settles the comparison or proves nothing: `preg_match(...) !== false` admits
    // both a match and none, and a rule further down reading it as "not false, so filled" would
    // claim a match the call may not have made.
    if let Some(proved) = filled_by_a_compared_call(hir, operator, left, right, subject, positive) {
        return proved;
    }
    if let Some(proved) = a_compared_count(hir, operator, left, right, subject, positive) {
        return proved;
    }
    if let Some(proved) = a_compared_slot(hir, operator, left, right, subject, positive) {
        return Some(proved);
    }
    // Which side the subject is on decides the operator: `0 < $count` is `$count > 0`.
    let (operator, value, value_side, other_side) = match subject.wrote(hir, left) {
        true => (operator, left, left, right),
        false if subject.wrote(hir, right) => (operator.mirrored(), right, right, left),
        false => return None,
    };
    // `$rows === []` and `$rows !== []`, which is the fourth way PHP writes "empty" and
    // the one the guard machinery could not read -- `empty()`, `count(...) === 0` and plain
    // truthiness all already settle it.
    //
    // Emphatically about *truth* rather than about null, so `strictly: false`: what the
    // comparison establishes is which side of falsy the value is on, and for an array those
    // are the same thing because `[]` is the only falsy array. The claim is wider than the
    // comparison for a value that is not an array -- `null !== []` holds and null is falsy
    // -- and the reason it is made anyway is that writing `!== []` of a nullable is already
    // a bug in the code being read, measured at zero sites on the reference project and at
    // no `possibly-null-*` finding lost.
    if let Some(empties) = empty_array_comparison(hir, operator, value_side, other_side) {
        let of = path_of(hir, value)?;
        return Some(match positive == empties {
            true => Proved::Null {
                of,
                strictly: false,
            },
            false => Proved::NotNull {
                of,
                refused: Refused::EveryFalsy,
            },
        });
    }

    // `$x !== ''`, and the else of `$x === ''`: whatever string the value is, it holds
    // something. Null is untouched by the strict spelling -- `null !== ''` holds -- and
    // ruled out with `false` by the loose one, which `null != ''` and `false != ''` both
    // fail. `'0' != ''` holds on PHP 8, so neither reaches the truthiness a bare `if ($x)`
    // proves. The branch where the comparison holds keeps what it had: the strict one is
    // read below as an identity against a value that is not null.
    if is_empty_string(hir, other_side) && !is_empty_string(hir, value_side) {
        let of = || path_of(hir, value);
        match (operator, positive) {
            (CompareOp::NotIdentical, true) | (CompareOp::Identical, false) => {
                return Some(Proved::NotEmptyString {
                    of: of()?,
                    like: None,
                });
            }
            (CompareOp::NotEqual, true) | (CompareOp::Equal, false) => {
                return Some(Proved::NotNull {
                    of: of()?,
                    refused: Refused::TheEmptyString,
                });
            }
            _ => {}
        }
    }

    // `$key == 'foo'` that held, and the else of `$key != 'foo'`. Only the branch it holds on: the
    // else of `==` leaves every kind open. Whether the literal spells a number -- `'1' == 1` holds
    // -- is read where its text is.
    if let ExprData::Literal {
        kind: LiteralKind::String,
        ..
    } = hir.expr(other_side)
        && !is_empty_string(hir, other_side)
        && matches!(
            (operator, positive),
            (CompareOp::Equal, true) | (CompareOp::NotEqual, false)
        )
    {
        return Some(Proved::LooselyEqualTo {
            of: path_of(hir, value)?,
            literal: other_side,
        });
    }

    // `$key != 'foo'`, and the else of `$key == 'foo'`: whatever else the value is, it is not
    // `'foo'` itself, which is loosely equal to `'foo'` as every value is to itself. Read as the
    // identity's else, which takes off only an alternative that *is* the value -- sound under the
    // loose operator, and silent about the `1 == '1'` it could also have ruled out.
    if scalar_literal(hir, other_side)
        && matches!(
            (operator, positive),
            (CompareOp::NotEqual, true) | (CompareOp::Equal, false)
        )
    {
        return Some(Proved::NotIdenticalTo {
            of: path_of(hir, value)?,
            literal: other_side,
        });
    }

    // `$x === 'draft'`, `$x === 0`, `$x !== self::EMPTY`. The other half of what
    // [`CompareOp::null_holds_whatever_it_faces`] answers for the relational operators,
    // and the half nothing had written: an identity that holds against something which
    // cannot be null proves the subject is not null, whatever else it leaves open.
    //
    // Only the branch the identity *holds* on says anything. The else of
    // `$x === 'draft'` holds null as readily as `'sent'`, which is the same reason the
    // relational arm below answers `None` on one side.
    if let Some(holds_when) = identity_against_a_non_null(hir, operator, other_side) {
        let of = path_of(hir, value)?;
        if positive == holds_when {
            // Against a string or a number, the identity names the kind outright:
            // `$key === 'draft'` on a `string|int` is a string. What a `mixed` becomes is
            // the reader's call, as it is for `is_string()`.
            if let ExprData::Literal {
                kind: kind @ (LiteralKind::String | LiteralKind::Int | LiteralKind::Float),
                ..
            } = hir.expr(other_side)
            {
                return Some(Proved::Kind {
                    of,
                    kind: match kind {
                        LiteralKind::String => phrost_model::BuiltinTy::String,
                        LiteralKind::Int => phrost_model::BuiltinTy::Int,
                        _ => phrost_model::BuiltinTy::Float,
                    },
                    holds: true,
                    settled: true,
                    // And which value, where the literal says one plainly: of a `'asc'|'desc'`
                    // it is the `'asc'`.
                    value: scalar_literal(hir, other_side).then_some(other_side),
                });
            }
            return Some(Proved::NotNull {
                of,
                refused: Refused::NullOnly,
            });
        }
        // The else of `$row === [null]` says nothing about null, but it does say the value
        // is not *that* array -- which, for a value whose every other slot is already the
        // literal's, rules one value out of the slot that is not. See
        // [`PathRoot::NotIdenticalTo`](crate::PathRoot::NotIdenticalTo).
        //
        // The same of a string or an int: `$key !== 'foo'` takes `'foo'` out of a
        // `'foo'|'bar'|int`, which is the reader's to see.
        return (literal_array(hir, other_side) || scalar_literal(hir, other_side)).then_some(
            Proved::NotIdenticalTo {
                of,
                literal: other_side,
            },
        );
    }

    // `$status === Status::Draft`, `$parent === $node->parentNode`. The same claim as the arm
    // above when the other side is never null, which is the declarations' to say -- so it is
    // named and left to the reader. Only the branch the identity holds on, for the same reason.
    if let Some(holds_when) = identity_against_a_declared_value(hir, operator, other_side) {
        return (positive == holds_when)
            .then(|| {
                Some(Proved::SentinelsRefusedBy {
                    of: path_of(hir, value)?,
                    other: path_of(hir, other_side)?,
                    compared_at: hir.expr(left).range().start(),
                })
            })
            .flatten();
    }

    let null_holds = operator.null_holds_whatever_it_faces()?;
    let of = path_of(hir, value)?;
    // Both sentinels and nothing about truth: `$n >= 0` holds for a `0`, which is falsy.
    // `false` goes with null because it compares as the least bool, so `$at > 0` on the
    // `int|false` of `strtotime()` leaves an `int`.
    (positive != null_holds).then_some(Proved::NotNull {
        of,
        refused: Refused::TheSentinels,
    })
}

/// What a value reached through `?->` proves about the receivers it was reached through.
///
/// `if ($request?->firstInvoiceDate !== NULL)` is a guard about `$request` as much as about the
/// property, and every reader of that branch needs it to be: the body of it is written
/// `$request->firstInvoiceDate`, with a plain arrow, because the author already knows. Without this
/// that line reads as a null receiver -- a false positive on the one shape the operator exists for.
///
/// Only through `?->`. A plain `$a->b !== null` says nothing about `$a`: had it been null the
/// program would have died at the arrow rather than compared against one, so the test is not
/// evidence, it is downstream of an assumption.
///
/// Never in the other direction. `$a?->b === null` is true both where `$b` is null and where `$a`
/// is, which is exactly the ambiguity the operator introduces.
pub(crate) fn through_a_nullsafe_chain(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    if let Some(reached) = reached_non_null(hir, condition, positive) {
        return Some(Proved::NotNull {
            of: nullsafe_receiver(hir, reached, subject)?,
            refused: Refused::NullOnly,
        });
    }
    // `$order?->status === Status::Draft`: non-null when the constant is, which the reader knows --
    // and the same of any value the declarations settle, `$order?->owner === $user`.
    let (reached, constant) = reached_identical_to_a_declared_value(hir, condition, positive)?;
    Some(Proved::SentinelsRefusedBy {
        of: nullsafe_receiver(hir, reached, subject)?,
        other: path_of(hir, constant)?,
        compared_at: hir.expr(condition).range().start(),
    })
}

/// The operand of a strict identity reached through `?->`, and the value it is compared with, on the
/// branch where the identity holds. See [`identity_against_a_declared_value`].
fn reached_identical_to_a_declared_value(
    hir: &FileHir,
    condition: ExprId,
    positive: bool,
) -> Option<(ExprId, ExprId)> {
    let ExprData::Comparison {
        operator,
        left,
        right,
        ..
    } = hir.expr(condition)
    else {
        return None;
    };
    // The side reached through `?->` is the one asked about; the other is the value. Both may be
    // values the declarations settle -- `$a?->b === $c` -- so which is which is told by the arrow.
    [(*left, *right), (*right, *left)]
        .into_iter()
        .filter(|(reached, _)| reached_through_a_nullsafe_arrow(hir, *reached))
        .find_map(|(reached, constant)| {
            (identity_against_a_declared_value(hir, *operator, constant)? == positive)
                .then_some((reached, constant))
        })
}

/// Whether an operand of a logical chain writes to the subject.
///
/// Walked rather than matched on the operand itself, because the assignment can be anywhere inside
/// it -- `$c && ($x = f()) !== NULL` is the same rebinding written around a comparison.
pub(crate) fn rebinds(hir: &FileHir, operand: ExprId, subject: Subject<'_>) -> bool {
    let mut found = false;
    crate::walk::visit_expression(hir, operand, &mut |hir, expr| {
        if let ExprData::Assign { target, .. } = hir.expr(expr)
            && subject.is(hir, *target)
        {
            found = true;
        }
    });
    found
}

/// The expression a condition proves is not null, where it proves that about one at all.
fn reached_non_null(hir: &FileHir, condition: ExprId, positive: bool) -> Option<ExprId> {
    match hir.expr(condition) {
        // `$x !== null`, `isset($x)`, `!empty($x)` -- the negated spellings arrive with `positive`
        // already flipped, which is what the `NullTest` arm below relies on too.
        ExprData::NullTest { value, .. } if !positive => Some(*value),
        // An object is not null, whichever class it turns out to be.
        ExprData::Instanceof { value, .. } if positive => Some(*value),
        // The bare truthiness test, `if ($request?->date)`. Only these two shapes, because they are
        // the ones a `?->` can produce: anything else is an operator's result rather than a value
        // reached through a chain.
        ExprData::PropertyAccess { .. } | ExprData::MethodCall { .. } if positive => {
            Some(condition)
        }
        // `$order?->status === 'paid'`, and the else of `!==`: identical to something that cannot
        // be null, so not null either. The operand that is not the literal is the one reached.
        ExprData::Comparison {
            operator,
            left,
            right,
            ..
        } => [(*left, *right), (*right, *left)]
            .into_iter()
            .find_map(|(reached, other)| {
                (identity_against_a_non_null(hir, *operator, other)? == positive).then_some(reached)
            }),
        // `in_array($order?->status, ['paid', 'sent'], true)` that held: the needle is one of the
        // haystack's values, and none of them is null.
        ExprData::FunctionCall { name, args, .. } if positive => {
            let (needle, haystack) = strict_in_array(hir, *name, *args)?;
            let ExprData::ArrayLiteral { elements, .. } = hir.expr(haystack) else {
                return None;
            };
            let elements = hir.expr_list(*elements);
            (!elements.is_empty()
                && elements.iter().all(|&element| {
                    matches!(
                        hir.expr(element),
                        ExprData::Literal { kind, .. } if *kind != LiteralKind::Null
                    )
                }))
            .then_some(needle)
        }
        _ => None,
    }
}

/// The subject's path, when `expression` reaches its value through a `?->` on it.
///
/// Walked receiver-inwards through plain arrows as well as nullsafe ones, because PHP's `?->`
/// short-circuits the whole chain rather than one link: `$a?->b->c` is null when `$a` is, so a
/// non-null result proves `$a` was there. What each link must be is the *step onto the subject* --
/// that one has to be nullsafe, or the test is downstream of an assumption rather than evidence
/// for it.
fn nullsafe_receiver(hir: &FileHir, expression: ExprId, subject: Subject<'_>) -> Option<ValuePath> {
    let mut current = expression;
    loop {
        let (receiver, nullsafe) = match hir.expr(current) {
            ExprData::PropertyAccess {
                receiver, nullsafe, ..
            } => (*receiver, *nullsafe),
            ExprData::MethodCall {
                receiver, nullsafe, ..
            } => (*receiver, *nullsafe),
            _ => return None,
        };
        if nullsafe && subject.wrote(hir, receiver) {
            return path_of(hir, receiver);
        }
        current = receiver;
    }
}

/// The right operand of a `??` that a guard on the result can rule out, and so prove the value came
/// from the left.
///
/// `NULL` first, and then the falsy literals a truthiness test refuses: `if ($m->items ?? [])` holds
/// only where `$m->items` was set and held something, so `$m` was not null -- a template asks that
/// way before it counts. Only literals this layer can read without the text: the empty string by its
/// length, since `''` and `""` are the only string literals two bytes long, and zero by its value.
/// `'0'` and `0.0` are falsy too and are left out, because telling them from `'a'` and `1.5` needs
/// the characters, which the tree does not keep.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fallback {
    Null,
    False,
    EmptyString,
    /// `0` or `[]`: falsy, and refused by nothing short of a truthiness test.
    Falsy,
}

impl Fallback {
    fn of(hir: &FileHir, right: ExprId) -> Option<Self> {
        if path_of(hir, right).is_some_and(|it| it.names_null()) {
            return Some(Self::Null);
        }
        match hir.expr(right) {
            ExprData::Literal {
                kind: LiteralKind::False,
                ..
            } => Some(Self::False),
            ExprData::Literal {
                kind: LiteralKind::Int,
                int: Some(0),
                ..
            } => Some(Self::Falsy),
            ExprData::Literal {
                kind: LiteralKind::String,
                range,
                ..
            } if u32::from(range.len()) == 2 => Some(Self::EmptyString),
            _ if is_an_empty_array(hir, right) => Some(Self::Falsy),
            _ => None,
        }
    }

    /// Whether a claim true of the coalesce's result is false of this fallback -- so the result was
    /// not the fallback, and came from the left.
    ///
    /// An object is never one of these literals, so a class claim rules every one out; the rest is
    /// which values the guard refused. A kind is not enough on its own: `is_array($x ?? [])` holds
    /// of the fallback itself.
    fn ruled_out_by(self, proved: &Proved) -> bool {
        if self == Self::Null {
            return rules_out_null(proved);
        }
        match proved {
            Proved::Class { .. } | Proved::OneOfClasses { .. } => true,
            Proved::NotNull { refused, .. } => match self {
                Self::False => refused.takes_the_false(),
                Self::EmptyString => {
                    matches!(refused, Refused::TheEmptyString | Refused::EveryFalsy)
                }
                Self::Falsy => *refused == Refused::EveryFalsy,
                Self::Null => unreachable!("answered above"),
            },
            Proved::EitherOf(parts) => {
                !parts.is_empty() && parts.iter().all(|part| self.ruled_out_by(part))
            }
            _ => false,
        }
    }
}

/// Whether an expression is read through a `?->` anywhere along its chain of receivers.
fn reached_through_a_nullsafe_arrow(hir: &FileHir, expression: ExprId) -> bool {
    let mut current = expression;
    loop {
        let (receiver, nullsafe) = match hir.expr(current) {
            ExprData::PropertyAccess {
                receiver, nullsafe, ..
            }
            | ExprData::MethodCall {
                receiver, nullsafe, ..
            } => (*receiver, *nullsafe),
            _ => return false,
        };
        if nullsafe {
            return true;
        }
        current = receiver;
    }
}

/// Every `... ?? <fallback>` in the file whose fallback a guard can rule out, by range and in source
/// order, found once per tree.
///
/// A superset of what [`proved_over_a_coalesce`] reads: the same shape, anywhere in the file.
fn guarded_coalesces(hir: &FileHir) -> &[phrost_model::TextRange] {
    hir.derived(phrost_hir::Derived::Coalesces, |hir| {
        let mut found = Vec::new();
        Scope::visit_every_expression(hir, &mut |hir, id| {
            if let ExprData::Coalesce { right, range, .. } = hir.expr(id)
                && Fallback::of(hir, *right).is_some()
            {
                found.push(*range);
            }
        });
        found.sort_by_key(|range: &phrost_model::TextRange| range.start());
        found
    })
}

/// What a guard written over `$row['vin'] ?? NULL` proves about `$row['vin']`, and about `$row`.
///
/// About the left operand itself, on both sides: `is_array($data['items'] ?? NULL)` holds of the
/// coalesce, and the coalesce *is* `$data['items']` wherever that is set and not null -- so the
/// claim holds of it too, and where it is absent a read of it is a null the claim was also about.
/// The idiom is how code reads a decoded payload, `is_array($d['x'] ?? NULL) ? $d['x'] : []`, and
/// reading only the container left the then-branch's `$d['x']` as `mixed` -- 90 sites on one
/// Drupal project, 60 in Symfony.
///
/// `??` is the third construct that reads through a null instead of warning about one: when the
/// container is null the operator hands back the right operand, so a guard that rules a null out of
/// the *result* has ruled out the container being null as well -- the value can only have come from
/// the left. `is_array($record['decision'] ?? NULL) ? $record['decision'] : NULL` is the idiom, and
/// without this the then-branch reads `$record` as still possibly null.
///
/// The same holds of any fallback the guard refuses, which is [`Fallback`]: `if ($m->items ?? [])`
/// came from the left as surely as `is_array($m->items ?? NULL)` did. But only on the passing side,
/// and only where the claim rules the fallback out -- for the left operand too, since
/// `is_array($x ?? [])` holds of the `[]` and says nothing about `$x`. `NULL` alone keeps the left
/// operand's claim on both sides, because there the fallback *is* what an absent left operand reads
/// as.
///
/// A fallback that is anything else -- `$a['k'] ?? $default` -- may be the result, and a claim about
/// the result then says nothing about `$a` at all.
///
/// What counts as ruling the fallback out is answered by reading the same condition again, about the
/// coalesce itself, rather than by listing the guards that do -- that list is [`proved_about`], and
/// a second copy of it here is the copy that would learn nothing new.
pub(crate) fn proved_over_a_coalesce(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
) -> Option<Proved> {
    // The prefilter: the file's guarded coalesces are known once, and a condition holding none of
    // them -- which is nearly every condition -- is not walked. This was asked of every
    // sub-condition of every guard at every position, and walking each was a tenth of checking a
    // long file.
    let within = hir.expr(condition).range();
    let coalesces = guarded_coalesces(hir);
    let first = coalesces.partition_point(|range| range.start() < within.start());
    if !coalesces[first..]
        .iter()
        .take_while(|range| range.start() < within.end())
        .any(|range| within.contains_range(*range))
    {
        return None;
    }

    let mut found = None;
    crate::walk::visit_expression(hir, condition, &mut |hir, id| {
        if found.is_some() {
            return;
        }
        let ExprData::Coalesce { left, right, .. } = hir.expr(id) else {
            return;
        };
        let Some(fallback) = Fallback::of(hir, *right) else {
            return;
        };
        let Some(result) = path_of(hir, id) else {
            return;
        };
        if subject.is(hir, *left) {
            if let Some(itself) = path_of(hir, *left) {
                found = Some((itself, result, true, fallback));
            }
        } else if let Some(mine) = subject.reached_through(hir, *left) {
            found = Some((mine, result, false, fallback));
        }
    });

    let (mine, result, itself, fallback) = found?;
    // Nothing to prove on the failing side but about the left operand of a `?? NULL`: a guard that
    // did not hold leaves the container null, the key absent, or the value null, and those are not
    // one answer -- and past `NULL` it may have failed of the fallback itself.
    if !positive && !(itself && fallback == Fallback::Null) {
        return None;
    }
    let proved = proved_about(
        hir,
        condition,
        Subject::Expression(&result),
        positive,
        flags,
    )?;
    if itself {
        // The left operand itself. Its own path, rather than the coalesce's, is what the claim is
        // about: read about the coalesce, a failing `is_array` would put the right operand's null
        // into a value that may never have held one.
        if fallback != Fallback::Null && !fallback.ruled_out_by(&proved) {
            return None;
        }
        return Some(proved.reaimed(&result, &mine));
    }
    fallback.ruled_out_by(&proved).then_some(Proved::NotNull {
        of: mine,
        refused: Refused::NullOnly,
    })
}

/// Whether a claim says the value it is about cannot be null.
///
/// The two that need saying: `Kind` rules null out only when it *names* a kind that is not null --
/// `!is_string($x)` leaves a null -- and `EitherOf` needs every operand to, because any one of them
/// may be the one that held.
fn rules_out_null(proved: &Proved) -> bool {
    match proved {
        Proved::Class { .. }
        | Proved::NotNull { .. }
        | Proved::HoldsKey { .. }
        | Proved::NoneOfKinds { .. }
        | Proved::OneOfClasses { .. } => true,
        Proved::Kind { kind, holds, .. } => {
            *holds
                && *kind != phrost_model::BuiltinTy::Null
                && *kind != phrost_model::BuiltinTy::Mixed
        }
        Proved::EitherOf(parts) => !parts.is_empty() && parts.iter().all(rules_out_null),
        _ => false,
    }
}

/// `$work['type'] === 'Illust'` read about `$work` itself: the tagged-union reading, a claim about
/// which arms of a union of shapes the value can be. See [`PathRoot::SlotIs`](crate::PathRoot::SlotIs).
///
/// Only one step below the subject, under a key the literal settles, against a string or int
/// literal. A `switch` compares loosely, so the loose operators are read too, marked so: `'1' ==
/// '01'` holds where `===` does not, and whether a literal spells a number is in its text, which
/// the reader has and this layer does not.
fn a_compared_slot(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    left: ExprId,
    right: ExprId,
    subject: Subject<'_>,
    positive: bool,
) -> Option<Proved> {
    use phrost_hir::body::CompareOp;
    let (slot, literal) = match (hir.expr(left), hir.expr(right)) {
        (ExprData::Index { .. }, _) if scalar_literal(hir, right) => (left, right),
        (_, ExprData::Index { .. }) if scalar_literal(hir, left) => (right, left),
        _ => return None,
    };
    let ExprData::Index {
        base,
        key: Some(key),
        ..
    } = hir.expr(slot)
    else {
        return None;
    };
    if !subject.wrote(hir, *base) {
        return None;
    }
    let (holds, strict) = match operator {
        CompareOp::Identical => (positive, true),
        CompareOp::NotIdentical => (!positive, true),
        CompareOp::Equal => (positive, false),
        CompareOp::NotEqual => (!positive, false),
        _ => return None,
    };
    Some(Proved::SlotIs {
        of: path_of(hir, *base)?,
        key: key.clone(),
        literal,
        holds,
        strict,
    })
}
