//! What a single condition proves about a subject directly, and the helpers it reads operands with.

use super::*;

pub(crate) fn proved_directly(
    hir: &FileHir,
    condition: ExprId,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
) -> Option<Proved> {
    // The subject tested on its own: `if ($app)`, `if ($this->application)`. Checked before the
    // shapes below because a bare `$flag` is also how a boolean written down earlier is tested, and
    // the only thing telling those apart is whether the condition is the subject.
    if subject.is(hir, condition)
        && let Some(path) = path_of(hir, condition)
    {
        return Some(match positive {
            // Truthiness on both sides. It rules out every falsy value, and the type layer can name
            // two of them: `array|false` from the standard library leaves an `array`.
            true => Proved::NotNull {
                of: path,
                refused: Refused::EveryFalsy,
            },
            // `if (!$count)` on a `?int` proves nothing, and only the type layer knows that.
            false => Proved::Null {
                of: path,
                strictly: false,
            },
        });
    }

    if let Some(proved) = proved_over_a_coalesce(hir, condition, subject, positive, flags) {
        return Some(proved);
    }

    // `if (preg_match($p, $s, $m))`: the call is truthy exactly when it filled `$m`, so the test
    // is a test of `$m` -- see [`filled_when_truthy`].
    if let Some(of) = filled_when_truthy(hir, condition, subject) {
        return Some(truthiness_of(of, positive));
    }
    // `if (count($m))` and `if (!count($m))`: a count is truthy exactly when the array holds
    // something, which is what a test of the array's own truth asks.
    if let Some(of) = counted_subject(hir, condition, subject) {
        return Some(truthiness_of(of, positive));
    }

    match hir.expr(condition) {
        ExprData::Instanceof { value, class, .. } if positive => subject
            .wrote(hir, *value)
            .then(|| path_of(hir, *value))
            .flatten()
            .map(|of| Proved::Class {
                of,
                class: *class,
                names: false,
            }),
        // `$x instanceof T` being false names no class of its own -- but it says which of the
        // alternatives the value is not, and where the declaration listed them that leaves one.
        ExprData::Instanceof { value, class, .. } => subject
            .wrote(hir, *value)
            .then(|| path_of(hir, *value))
            .flatten()
            .map(|of| Proved::NotClass {
                of,
                class: *class,
                exactly: false,
            }),
        ExprData::Not { value, .. } => proved_about(hir, *value, subject, !positive, flags),
        // `is_string($x)` and its neighbours. The one shape where a guard says what kind of value it
        // is without naming a class, and the useful half is usually the negative one: after
        // `if (is_string($x)) { return; }` a `Foo|string` is a `Foo`.
        ExprData::FunctionCall { name, args, .. } => {
            if let Some(proved) = in_array_of_non_objects(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            if let Some(proved) = element_test(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            // `instanceof` spelled as a call, which is how a class held in a constant is tested.
            if let Some(proved) = class_test(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            if let Some(proved) = key_test(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            if let Some(proved) = needle_test(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            if let Some(proved) = loose_in_strings(hir, *name, *args, subject, positive) {
                return Some(proved);
            }
            // A function whose docblock says what its `true` means about an argument:
            // `@phpstan-assert-if-true WP_Error $thing` on WordPress's `is_wp_error`, and every
            // project's own `isValidFoo($x)` helper. Read only where the oracle says the name is
            // declared with such a tag -- see [`AssertsArguments`] for why the gate is not merely
            // an optimisation -- and only where `type_predicate` declines, so `is_string($x)`
            // keeps the answer that knows what the value *is* rather than what a tag claims.
            let Some(kind) = type_predicate(hir.name_ref(*name).path.as_str()) else {
                // A test that names no single kind can still rule a sentinel out, and several of
                // PHP's do -- not all of them the same one.
                if positive
                    && let Some(rules_out) = RulesOut::of(hir.name_ref(*name).path.as_str())
                    && let Some(first) = hir.expr_list(*args).first()
                    && let Some(tested) = positional_argument(hir, *first)
                    && subject.wrote(hir, tested)
                    && let Some(of) = path_of(hir, tested)
                {
                    return Some(Proved::NoneOfKinds {
                        of,
                        refused: rules_out.refused,
                        kinds: rules_out.kinds,
                    });
                }
                if !flags.asserts(hir, *name) {
                    return None;
                }
                return asserted_argument_of(
                    hir,
                    Callee::Function(*name),
                    *args,
                    subject,
                    positive,
                );
            };
            let [only] = hir.expr_list(*args) else {
                return None;
            };
            let tested = positional_argument(hir, *only)?;
            if !subject.wrote(hir, tested) {
                // `is_string($box->value)` says nothing about `$box` itself -- only about which
                // class it can be, where the property tells them apart.
                return match hir.expr(tested) {
                    ExprData::PropertyAccess {
                        receiver,
                        name: Some(property),
                        nullsafe: false,
                        ..
                    } if kind != phrost_model::BuiltinTy::Null && subject.wrote(hir, *receiver) => {
                        Some(Proved::MemberKind {
                            of: path_of(hir, *receiver)?,
                            property: property.clone(),
                            kind,
                            holds: positive,
                        })
                    }
                    _ => None,
                };
            }
            let of = path_of(hir, tested)?;
            // `is_null` is the null test spelled as a call, and the reader already has an answer
            // for that one which knows more than "not of this kind".
            Some(match kind {
                phrost_model::BuiltinTy::Null => match positive {
                    true => Proved::Null { of, strictly: true },
                    // `!is_null($x)` names null and nothing else, the way `!== null` does.
                    false => Proved::NotNull {
                        of,
                        refused: Refused::NullOnly,
                    },
                },
                kind => Proved::Kind {
                    of,
                    kind,
                    holds: positive,
                    settled: true,
                    value: None,
                },
            })
        }
        // `if ($file = $this->load())`, which is the idiom for "get it and use it if it is there".
        //
        // The claim is about the right-hand side rather than about the name, even though the name is
        // what the subject matched: the guard sits at the assignment's own position, and asking what
        // the name held *there* would be asking from before the assignment ran.
        ExprData::Assign { target, .. } if subject.is(hir, *target) => {
            // The whole assignment and not its right-hand side, so a `/** @var T $x */` written
            // above the `if` still wins -- it is recorded on the assignment, and reading only the
            // value would step past it.
            let of = path_of(hir, condition)?;
            Some(match positive {
                // `if ($row = $this->fetch())` is a truthiness test on what was just assigned.
                true => Proved::NotNull {
                    of,
                    refused: Refused::EveryFalsy,
                },
                false => Proved::Null {
                    of,
                    strictly: false,
                },
            })
        }
        // The same node with the subject on the *other* side. `if ($handlerIsNew = null === $handler)`
        // is PHP's way of asking a question and remembering the answer, and what it proves about
        // `$handler` is whatever its value proves -- the truth of an assignment is the truth of what
        // was assigned. Symfony's `ErrorHandler::register` is written that way.
        //
        // Only where the value is itself a *test*. `if ($refund = $application->getRefundInfo())`
        // tests what the call returned, and reading it as a claim about `$application` makes the
        // call's receiver the subject of a test that is about its result -- which displaced the
        // `instanceof` beside it on one real project and lost a method the subclass declares.
        ExprData::Assign { value, .. }
            if matches!(
                hir.expr(*value),
                ExprData::NullTest { .. }
                    | ExprData::Comparison { .. }
                    | ExprData::BoolTest { .. }
                    | ExprData::Instanceof { .. }
                    | ExprData::Not { .. }
                    | ExprData::Logical { .. }
            ) =>
        {
            proved_about(hir, *value, subject, positive, flags)
        }
        ExprData::Logical {
            operator,
            left,
            right,
            ..
        } => {
            let carries = match (operator, positive) {
                (LogicalOp::And, true) | (LogicalOp::Or, false) => true,
                (LogicalOp::And, false) | (LogicalOp::Or, true) => false,
            };
            // Both operands hold, so both claims are true and taking whichever came first was wrong.
            // `if (($x = $this->find()) && $x instanceof Special)` is the idiom for "get it, and use
            // it if it is the kind I need", and taking the left one meant the assignment's "it is not
            // null" won over the `instanceof`'s "it is a `Special`" -- so every call to `Special`'s own
            // API in the branch read as undefined.
            // `$x instanceof A || $x instanceof B` holding says the value is one of them, which
            // neither operand says on its own -- so the `||` is read whole rather than dropped.
            // `!carries` is exactly `(Or, holding)` or `(And, not holding)`, so the operator alone
            // says which spelling of the disjunction this is -- and both prove the same union.
            if !carries
                && let Some(proved) = one_of_instanceof(
                    hir,
                    condition,
                    subject,
                    *operator,
                    matches!(operator, LogicalOp::And),
                )
            {
                return Some(proved);
            }

            // The same disjunction when its operands are not all `instanceof`.
            // `is_string($x) || $x instanceof Foo` proves `string|Foo`, and so does
            // `!is_string($x) && !$x instanceof Foo` past a `throw` -- the second is how an
            // early-return guard with two alternatives is written, and it was the shape a borrowed
            // corpus reported as narrowing nothing at all.
            //
            // After `one_of_instanceof`, not instead of it: several `instanceof` ask which of the
            // *declaration's* alternatives are left, which is a sharper answer than the union of
            // what each operand narrows to on its own.
            if !carries
                && let Some(proved) = either_of_claims(hir, condition, subject, *operator, flags)
            {
                return Some(proved);
            }
            if !carries
                && let Some(proved) = kept_or_rebound(hir, condition, subject, *operator, flags)
            {
                return Some(proved);
            }

            // An assignment to the subject on the right rebinds it, so whatever the left proved is
            // about the value it held *before* and does not carry across:
            // `if (!empty($ids) && $ids = reset($ids))` leaves `$ids` holding what `reset` returned,
            // and composing the two claims anchored the answer on the name instead -- `not null not
            // null $ids`, with the value the assignment produced nowhere in it.
            if carries && rebinds(hir, *right, subject) {
                return proved_about(hir, *right, subject, positive, flags);
            }

            carries
                .then(|| {
                    let (left_expr, right_expr) = (*left, *right);
                    let left = proved_about(hir, left_expr, subject, positive, flags);
                    let right = proved_about(hir, right_expr, subject, positive, flags);
                    match (left, right) {
                        (Some(left), Some(right)) => Some(left.and_also(right, flags.at)),
                        (Some(found), None) => Some(through_the_base(
                            hir, right_expr, subject, positive, flags, found,
                        )),
                        (None, Some(found)) => Some(through_the_base(
                            hir, left_expr, subject, positive, flags, found,
                        )),
                        (None, None) => None,
                    }
                })
                .flatten()
        }
        // A comparison against null, `isset`, or `empty`. All four spellings arrive here as "the
        // value is null", with the negated ones already wrapped in a `Not` that flipped `positive`.
        ExprData::NullTest { value, kind, .. } if subject.wrote(hir, *value) => {
            let of = path_of(hir, *value)?;
            Some(match positive {
                true => Proved::Null {
                    of,
                    strictly: kind.strict(),
                },
                // `$x !== null` and `isset` say exactly that; `$x != null` and `!empty` say
                // truthy, which also says it -- and says more, which `refused` carries across.
                false => Proved::NotNull {
                    of,
                    refused: match kind {
                        _ if kind.strict() => Refused::NullOnly,
                        // `strlen($x) > 0` leaves a string that holds something, and `'0'` does.
                        NullTestKind::Length => Refused::TheEmptyString,
                        _ => Refused::EveryFalsy,
                    },
                },
            })
        }
        // The same test, asked about something the tested path was reached through. `isset` and
        // `empty` answer rather than warn when a null is anywhere along the way, so `isset` holding,
        // or `empty` failing, says `$row` is there as plainly as it says the element is.
        //
        // And that it is not `false`: asked of PHP 8.5, `isset($row['key'])` is false and
        // `empty($row['key'])` true for a `$row` that is `false`, `true` or `0`, so the sentinel
        // `parse_url()` and the rest of the standard library hand back is gone too. Not every falsy
        // value -- `isset('0'[0])` holds.
        //
        // Only the present side proves anything: it being false leaves `$row` null, an array
        // without the key, or an array whose value is null, and those are not one answer.
        //
        // `empty` was left out of this for a while, on a measurement whose new findings all traced
        // to other gaps the extra precision reached. Re-measured with those closed it was the other
        // way round: `if (empty($comment->comment_ID)) { return; }` is how WordPress guards what
        // `get_comment()` may not have found, and reading it took 190 findings off that corpus.
        // The same, where the tested path is a key written on the subject itself: the container is
        // not only there but holds that key, which tells the arms of a union of shapes apart.
        ExprData::NullTest { value, kind, .. }
            if !positive
                && kind.reads_through_null()
                && let ExprData::Index {
                    base,
                    key: Some(key),
                    ..
                } = hir.expr(*value)
                && subject.wrote(hir, *base) =>
        {
            Some(Proved::HoldsKey {
                of: path_of(hir, *base)?,
                key: key.clone(),
            })
        }
        ExprData::NullTest { value, kind, .. }
            if !positive
                && kind.reads_through_null()
                && let Some(of) = subject.reached_through(hir, *value) =>
        {
            Some(Proved::NotNull {
                of,
                refused: Refused::TheSentinels,
            })
        }
        // `isset($map[$key])` that held, for the key: the same claim `array_key_exists` makes, and
        // the commoner spelling of it.
        ExprData::NullTest {
            value,
            kind: NullTestKind::Isset,
            ..
        } if !positive => match hir.expr(*value) {
            ExprData::Index {
                base,
                index: Some(key),
                ..
            } if subject.wrote(hir, *key) => Some(Proved::KeyOf {
                of: path_of(hir, *key)?,
                container: path_of(hir, *base)?,
            }),
            _ => None,
        },
        ExprData::NullTest { .. } => None,
        // `$x === false`, and `$x !== false` arriving here as its `Not`. The negative side is the
        // useful one and is why this exists: `strpos($h, $n) !== false` is how the standard library
        // reports "found", and below that guard the value is the `int` and not the `int|false` the
        // signature promised.
        //
        // `Kind` rather than a claim of its own, because the machinery that removes an operand from
        // a union already reads it -- `BuiltinTy::False` is an operand like any other.
        ExprData::BoolTest {
            value, expected, ..
        } if subject.wrote(hir, *value) => Some(Proved::Kind {
            of: path_of(hir, *value)?,
            kind: match expected {
                true => phrost_model::BuiltinTy::True,
                false => phrost_model::BuiltinTy::False,
            },
            holds: positive,
            // `=== false` names the value outright, the way a predicate names a kind.
            settled: true,
            value: None,
        }),
        // `if ($count > 0)`, and the early return `if ($count <= 0) { return; }`.
        //
        // A relational comparison rules null and `false` out of exactly one of its branches, and for
        // `>` and `<=` it does so whatever it was compared against -- see
        // [`CompareOp::null_holds_whatever_it_faces`], which carries the measurement. The branch
        // neither sentinel can be in is the one that proves not-null.
        //
        // The other branch proves *nothing*, which is why this answers `None` there rather than the
        // `Null` claim the shape invites: the else of `$count > 0` holds `-5` as readily as it holds
        // null, and a `Proved::Null` would be a claim wider than the truth in the one direction
        // that silences real findings.
        ExprData::Comparison {
            operator,
            left,
            right,
            ..
        } => match compared_flag(hir, *operator, *left, *right, subject, positive, flags) {
            Some(proved) => proved,
            None => proved_by_comparison(hir, *operator, *left, *right, subject, positive),
        },
        // `false === is_string($x)`, `false === $x instanceof Y` -- a strict comparison against a
        // boolean written around something other than the subject is `!` spelled with an operator,
        // so it reads exactly like the `Not` arm above: what is inside is a guard about `subject`
        // in its own right, read at whichever polarity the literal asks for. `=== false` flips it
        // and `=== true` leaves it alone. The node exists only for the strict spelling, so there is
        // no loose `== false` here to get this wrong on.
        // `preg_match(...) !== false`: the call answers `0|1|false`, so not being `false` is not
        // being truthy -- a `0` passes it with nothing written. The reading below is right for a
        // value that is a bool and nothing else, which is what the predicates it serves answer.
        ExprData::BoolTest {
            value, expected, ..
        } if filled_when_truthy(hir, *value, subject).is_some() => {
            let of = filled_when_truthy(hir, *value, subject)?;
            Answer::settled(of, |answer| (answer == Answer::Bool(*expected)) == positive)
        }
        ExprData::BoolTest {
            value, expected, ..
        } => proved_about(hir, *value, subject, positive == *expected, flags),
        // A boolean method called on the subject. What it proves is written on the method, which is
        // in another file, so this names the call and the reader looks the tag up.
        ExprData::MethodCall {
            receiver,
            name: Some(method),
            ..
        } if subject.wrote(hir, *receiver) => Some(Proved::Asserted {
            receiver: path_of(hir, *receiver)?,
            method: method.clone(),
            when_true: positive,
        }),
        // The receiver is not the subject -- `$validator->isUser($x)` -- so what may prove
        // something is one of the *arguments* instead. Reached only when the arm above's guard
        // fails, which keeps the receiver form -- the more specific claim when both are true, as
        // for `$x->isX($x)` -- taking priority.
        ExprData::MethodCall {
            receiver,
            name: Some(method),
            args,
            ..
        } => asserted_argument_of(
            hir,
            Callee::Member {
                receiver: path_of(hir, *receiver)?,
                name: method.clone(),
            },
            *args,
            subject,
            positive,
        )
        .or_else(|| asserted_member_of(hir, *receiver, method, false, subject, positive, flags)),
        // A static call has no receiver the narrowed value could be, so it is always read as the
        // argument form: `Validator::isUser($x)`.
        ExprData::StaticCall {
            class,
            name: Some(method),
            args,
            ..
        } => asserted_argument_of(
            hir,
            Callee::Member {
                receiver: ValuePath::of(crate::path::class_path_root(hir, *class)),
                name: method.clone(),
            },
            *args,
            subject,
            positive,
        ),
        // A boolean written down earlier and tested here. The recursion is where the flag's own
        // value gets read, so `$a = $x instanceof T; $b = $a; if ($b)` works for the same reason
        // `$a` alone does -- and the budget is what stops `$a = $b; $b = $a;` from being a hang.
        // Each step checks its own write against the guard, so a subject replaced anywhere between
        // the first flag and the test drops the claim.
        ExprData::Variable { name, .. } => {
            let flags = flags.spend()?;
            let written = flags.written(hir, name.as_str(), positive)?;
            if flags.rewritten(hir, subject, written.end) {
                return None;
            }
            let proved = proved_about(hir, written.value, subject, positive, flags)?;
            Some(proved.compared_where_tested(
                hir,
                flags,
                written.end,
                hir.expr(condition).range().start(),
            ))
        }
        // A property tested on its own, beside the subject on the same receiver: its `get` hook
        // may carry a tag about the subject -- `if ($sponsor->sponsored)` above
        // `$sponsor->sponsorName`, which PHP 8.4 lets a hook promise.
        ExprData::PropertyAccess {
            receiver,
            name: Some(property),
            ..
        } => asserted_member_of(hir, *receiver, property, true, subject, positive, flags),
        _ => None,
    }
}

/// The value a path is about once every claim it is the root of is looked through.
pub(crate) fn innermost(mut path: &ValuePath) -> &ValuePath {
    while path.steps.is_empty()
        && let Some((of, _)) = path.root.narrows()
    {
        path = of;
    }
    path
}

/// A claim about a slot, read through what the other half of the same condition proved about the
/// value the slot is reached through.
///
/// `$row === [] || $row['name'] === ''` failing proves two things: the row is not empty, and its
/// name is not `''`. The second is about `$row['name']` and the first only about `$row`, so the
/// first was dropped -- and the second, resolved where the guard stands, read the slot through a
/// `$row` that could still be the empty shape, and so handed back the null an absent key reads as.
/// Re-anchored on the narrowed row, the slot is read the way the code after the guard reads it.
///
/// One step up only, which is the shape written: a guard about `$a` beside one about `$a['b']['c']`
/// is left as it was.
fn through_the_base(
    hir: &FileHir,
    other: ExprId,
    subject: Subject<'_>,
    positive: bool,
    flags: Flags<'_>,
    found: Proved,
) -> Proved {
    let Subject::Expression(path) = subject else {
        return found;
    };
    let Some((last, above)) = path.steps.split_last() else {
        return found;
    };
    let base = ValuePath {
        root: path.root.clone(),
        steps: above.to_vec(),
        may_be_absent: path.may_be_absent,
    };
    match proved_about(hir, other, Subject::Expression(&base), positive, flags) {
        Some(about_the_base) => found.about(ValuePath {
            root: about_the_base.root(flags.at),
            steps: vec![last.clone()],
            may_be_absent: path.may_be_absent,
        }),
        None => found,
    }
}

/// The class an argument written `X::class` names.
///
/// `Foo::class` is spelled like a constant and is a string, case-insensitively -- PHP accepts
/// `Foo::CLASS`. Read here rather than through the path layer, which turns it into the string it
/// evaluates to and loses which class was named.
pub(crate) fn class_constant_of(hir: &FileHir, expr: ExprId) -> Option<ClassTarget> {
    // A named argument wraps what was passed.
    let expr = match hir.expr(expr) {
        ExprData::Argument { value, .. } => *value,
        _ => expr,
    };
    match hir.expr(expr) {
        ExprData::ClassConstAccess {
            class,
            name: Some(name),
            ..
        } if name.as_str().eq_ignore_ascii_case("class") => Some(*class),
        _ => None,
    }
}

/// The class an `assert(...)` call proves for `subject`.
///
/// A function, not a construct, and special-cased for the same reason every analyser special-cases
/// it: `assert($x instanceof T)` is written precisely to tell a reader -- and a tool -- what the value
/// is. Only the unqualified global name, because that is the one PHP resolves it to.
pub(crate) fn asserted_by_call(
    hir: &FileHir,
    statement: StmtId,
    subject: Subject<'_>,
    flags: Flags<'_>,
) -> Option<Proved> {
    let StmtData::Expr { expr, .. } = hir.stmt(statement) else {
        return None;
    };
    let args = match hir.expr(*expr) {
        ExprData::FunctionCall {
            name: called, args, ..
        } if hir
            .name_ref(*called)
            .path
            .as_str()
            .eq_ignore_ascii_case("assert") =>
        {
            return hir
                .expr_list(*args)
                .iter()
                .find_map(|&arg| proved_about(hir, arg, subject, true, flags));
        }
        ExprData::FunctionCall { args, .. }
        | ExprData::MethodCall { args, .. }
        | ExprData::StaticCall { args, .. } => *args,
        _ => return None,
    };
    // A callee that says the same thing of an argument: `@psalm-assert true $fact` on psl's
    // `invariant()`, PHPUnit's `assertTrue`. The argument's condition is then what `assert()` would
    // have been handed -- or its negation, for an asserted `false`. Positional only: which
    // parameter a named argument fills is the callee's to say, and this has the position.
    let (index, holds) = flags.condition_argument(hir, *expr)?;
    let list = hir.expr_list(args);
    // A named or spread argument at or before it -- the only two a call wraps -- and which one
    // fills the parameter is no longer the position.
    if list
        .iter()
        .take(index + 1)
        .any(|&arg| matches!(hir.expr(arg), ExprData::Argument { .. }))
    {
        return None;
    }
    proved_about(hir, *list.get(index)?, subject, holds, flags)
}

/// Whether a comparison is the subject against an empty array literal, and what a *true* comparison
/// then says about emptiness.
///
/// `Some(true)` for `=== []`, which holding means the value is empty; `Some(false)` for `!== []`,
/// which holding means it is not. `None` for anything else, the empty literal included on the wrong
/// side of a relational operator -- `$rows > []` is not a thing anybody writes and would not mean
/// this.
///
/// Only the *strict* spellings. `$rows == []` is a loose comparison that `0`, `''`, `null` and
/// `false` all satisfy, so it is a truthiness test rather than a claim about an array.
pub(crate) fn empty_array_comparison(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    value_side: ExprId,
    other_side: ExprId,
) -> Option<bool> {
    use phrost_hir::body::CompareOp;

    let empties = match operator {
        CompareOp::Identical => true,
        CompareOp::NotIdentical => false,
        _ => return None,
    };
    // The subject's own side must not also be the literal: `[] === []` says nothing about anything.
    if is_an_empty_array(hir, value_side) || !is_an_empty_array(hir, other_side) {
        return None;
    }
    Some(empties)
}

/// Whether a comparison is a *strict* identity against an operand that cannot be null, and which
/// branch it then holds on.
///
/// `Some(true)` for `===` and `Some(false)` for `!==`; `None` for a loose comparison, a relational
/// one, or an operand this layer cannot say is non-null.
///
/// Loose is excluded because it is wrong rather than merely weaker: `null == 0`, `null == ''` and
/// `null == []` all hold on PHP 8.5.10, so `$x == 0` says nothing about null at all. Only the
/// operands whose spelling settles it are admitted -- a literal that is not `null`, an array, a
/// `new`, and an operator whose result the operator itself decides. A constant, a call and a
/// property are all *usually* non-null and none of them is decidable here, so they are left to a
/// layer that can ask.
pub(crate) fn identity_against_a_non_null(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    other_side: ExprId,
) -> Option<bool> {
    use phrost_hir::body::CompareOp;

    let holds_when = match operator {
        CompareOp::Identical => true,
        CompareOp::NotIdentical => false,
        _ => return None,
    };
    let never_null = match hir.expr(other_side) {
        ExprData::Literal { kind, .. } => *kind != phrost_hir::body::LiteralKind::Null,
        ExprData::ArrayLiteral { .. } | ExprData::New { .. } | ExprData::Operator { .. } => true,
        // `Foo::class` is spelled like a constant and is a string.
        ExprData::ClassConstAccess {
            name: Some(name), ..
        } => name.as_str().eq_ignore_ascii_case("class"),
        _ => false,
    };
    never_null.then_some(holds_when)
}

/// Whether a comparison is a strict identity against a value the declarations settle, and which
/// branch it then holds on -- the half of [`identity_against_a_non_null`] this layer cannot settle.
///
/// An enum case is never null and `const NONE = null` always is, and both are spelled `X::Y`. A
/// variable, a property, an element and a call are the same question asked of something else:
/// `$parent === $node->parentNode` holds only where the two are one value, so whichever sentinel
/// one side cannot hold the other does not hold either -- and a `?DOMNode` compared with the
/// `DOMElement` a lookup found is not null where they matched. What each side holds is read where
/// the declarations are, through [`Proved::SentinelsRefusedBy`], so a side nothing describes proves
/// nothing. A global constant is not here: `PHP_EOL` and `null` are the two commonest, and neither
/// is a guard anybody writes.
pub(crate) fn identity_against_a_declared_value(
    hir: &FileHir,
    operator: phrost_hir::body::CompareOp,
    other_side: ExprId,
) -> Option<bool> {
    use phrost_hir::body::CompareOp;

    let holds_when = match operator {
        CompareOp::Identical => true,
        CompareOp::NotIdentical => false,
        _ => return None,
    };
    match hir.expr(other_side) {
        ExprData::ClassConstAccess {
            name: Some(name), ..
        } if !name.as_str().eq_ignore_ascii_case("class") => Some(holds_when),
        ExprData::Variable { .. }
        | ExprData::PropertyAccess { .. }
        | ExprData::StaticPropertyAccess { .. }
        | ExprData::Index { .. }
        | ExprData::MethodCall { .. }
        | ExprData::StaticCall { .. }
        | ExprData::FunctionCall { .. } => Some(holds_when),
        _ => None,
    }
}

/// Whether an expression is an array literal every entry of which is a scalar literal, under a key
/// the literal itself settles: `[null]`, `['a', null]`, `['id' => 0]`.
///
/// The only array an identity can be read against slot by slot. A variable, a call or a constant in
/// an entry is a value this layer cannot compare, a computed key names a slot it cannot identify,
/// and a spread brings slots from somewhere else. Bounded at eight entries, which is past any tuple
/// written by hand -- a comparison against a longer literal is a table, not a guard.
pub(crate) fn literal_array(hir: &FileHir, expr: ExprId) -> bool {
    let ExprData::ArrayLiteral { elements, .. } = hir.expr(expr) else {
        return false;
    };
    let elements = hir.expr_list(*elements);
    !elements.is_empty()
        && elements.len() <= 8
        && elements.iter().all(|&element| {
            let value = match hir.expr(element) {
                ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::LiteralKey { .. },
                    value,
                    ..
                } => *value,
                ExprData::ArrayElement { .. } => return false,
                _ => element,
            };
            matches!(hir.expr(value), ExprData::Literal { .. })
        })
}

/// Whether an expression is a string or int literal a reader may compare a literal type against:
/// `'foo'`, `0`. The empty string is not among them -- `NotEmptyString` says that one -- and nor is an
/// int written past what lowering keeps.
pub(crate) fn scalar_literal(hir: &FileHir, expr: ExprId) -> bool {
    match hir.expr(expr) {
        ExprData::Literal {
            kind: phrost_hir::body::LiteralKind::String,
            ..
        } => !is_empty_string(hir, expr),
        ExprData::Literal {
            kind: phrost_hir::body::LiteralKind::Int,
            int,
            ..
        } => int.is_some(),
        _ => false,
    }
}

/// Whether an expression is the literal `''`, in either quoting.
///
/// Read off the literal's length, since a body holds no text: two characters are the two quotes
/// and nothing between them. No other string literal is that short -- the magic constants that are
/// strings are spelled with nine.
pub(crate) fn is_empty_string(hir: &FileHir, expr: ExprId) -> bool {
    matches!(
        hir.expr(expr),
        ExprData::Literal { kind: LiteralKind::String, range, .. } if range.len() == 2.into()
    )
}
