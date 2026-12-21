//! Settling a conditional return type: which branch a call picks, what an unsettled call answers
//! with, and the tests -- instance, kind, absence, truthiness -- a branch's condition is made of.

use super::*;

impl IndexView<'_> {
    /// What a settled -- or unsettled -- conditional answers with.
    pub(crate) fn held_of_settled(
        &self,
        at: &CallFacts<'_>,
        settled: Settled,
        params: &[phrost_sema::ParamRow],
        scope: Option<RelativeScope>,
    ) -> Option<Held> {
        match settled {
            Settled::One(branch) => self.held_of_branch(at, branch, params, scope),
            // PHPStan's benevolent union, in the one vocabulary this layer has. `preg_replace($p,
            // $r, $value)` with `$value` a `mixed` is a `string`, an array or a null, and the union
            // says so -- but every check reads a union as a claim that each operand happens, and a
            // `strlen()` of it was an `incompatible-argument` about an array nothing suggested. The
            // `mixed` it came from says nothing and so is reported nowhere; a union built from it
            // must not say more. So where no branch names a class the answer is that `mixed`: a
            // scalar or array union offers nothing to complete, and claims what is not known. A
            // branch naming a class keeps the union, which has members to offer, and member checks
            // already read a union as "some operand".
            Settled::Unknown(branches) => {
                let joined = self.held_of_settled(at, Settled::Any(branches), params, scope)?;
                let names_a_class = match self.union_operands(at.offset, at.hir, &joined) {
                    Some(operands) => operands.iter().any(|operand| {
                        self.class_of_held(at.offset, at.hir, &operand.held)
                            .is_some()
                    }),
                    None => self.class_of_held(at.offset, at.hir, &joined).is_some(),
                };
                Some(match names_a_class {
                    true => joined,
                    false => Held::Builtin(BuiltinTy::Mixed),
                })
            }
            Settled::Any(branches) => {
                let mut held = Vec::with_capacity(branches.len());
                for branch in branches {
                    let one = self.held_of_branch(at, branch, params, scope.clone())?;
                    // `mixed` admits every other branch already, the absence included -- and a
                    // stored one is not a spelling the nullable constructor can see through:
                    // `?mixed` was the answer for a promise's `wait($unwrap)`.
                    if self.kind_of_held(at.hir, &one) == Some(BuiltinTy::Mixed) {
                        return Some(one);
                    }
                    held.push(one);
                }
                // A null in any branch belongs to the union, for `one_of`'s reason: an interned
                // `?string` is a spelling that constructor cannot see into, `?string|?string[]` is
                // the degenerate form no guard narrows, and a branch that is only the absence is the
                // nullable spelling of the rest -- `?Row`, never `Row|null` beside it.
                let nullable = held
                    .iter()
                    .any(|one| self.null_reach_of(at.hir, one) != crate::SentinelReach::Impossible);
                // A branch that is itself a union joins as its operands, so a type two branches
                // both name is named once: `class_implements()` is `A` for an object and `A|false`
                // for anything else, and joined whole the two read `A|A|false`.
                let rest = held
                    .into_iter()
                    .filter_map(|one| self.without_null(one))
                    .flat_map(|one| match self.union_operands(at.offset, at.hir, &one) {
                        Some(operands) => {
                            operands.into_iter().map(|operand| operand.held).collect()
                        }
                        None => vec![one],
                    })
                    .collect::<Vec<_>>();
                if rest.is_empty() {
                    return Some(Held::Builtin(BuiltinTy::Null));
                }
                let joined = Self::one_of(self.values_beside_their_kind(at.hir, rest));
                Some(match nullable {
                    true => Self::nullable(joined),
                    false => joined,
                })
            }
        }
    }

    /// Which branch of a conditional return type answers for this call -- or, where the call does not
    /// settle it, every branch it may take, each to be read for this call.
    ///
    /// `internal` is whether the callee is one of the runtime's own functions, declared in the
    /// stub set -- the only ones a test over an unknown argument answers benevolently for.
    pub(crate) fn settled_branch(
        &self,
        at: &CallFacts<'_>,
        contract: &phrost_sema::Contract,
        params: &[phrost_sema::ParamRow],
        internal: bool,
    ) -> Option<Settled> {
        if let phrost_sema::Contract::LiteralCases {
            argument,
            cases,
            otherwise,
        } = contract
        {
            let value = self.string_passed_or_defaulted(at, params, *argument)?;
            return Some(Settled::One(
                cases
                    .iter()
                    .find(|(literal, _)| literal.as_str() == value)
                    .map_or(otherwise.clone(), |(_, branch)| branch.clone()),
            ));
        }
        // A chain: the first link whose test picks it gives its branch, and every link passing on
        // gives the last. A link this cannot settle settles nothing -- what it would have picked is
        // unknown, and so is everything after it -- unless what it would have picked is only the
        // absence. Then the call is either that or whatever the rest of the chain settles, which is
        // the rest's answer with a null beside it: `$wpdb->get_results($wpdb->prepare(...))` is
        // `null` for a query nothing can read and `list<stdClass>|null` for any other, and both
        // together are what the declaration says about a query it cannot see.
        //
        // Not every branch the way a lone conditional is, and measured: `wp_unslash()` is a chain
        // whose last link hands its argument back, and read for the call it passed a superglobal's
        // `string|array` on -- 129 findings on WordPress, the ones its declaration's `mixed` was
        // chosen to keep out.
        if let phrost_sema::Contract::TestChain { cases, otherwise } = contract {
            return self
                .chain_settled(at, params, cases, otherwise, None)
                .map(Settled::of);
        }
        let phrost_sema::Contract::ConditionalReturn {
            argument,
            test,
            then,
            otherwise,
            by_default,
        } = contract
        else {
            // Every branch agreed at lowering, so there is nothing left for the call to settle.
            if let phrost_sema::Contract::AgreedReturn(branch) = contract {
                return Some(Settled::One(branch.clone()));
            }
            return None;
        };
        let holds = self.test_holds(at, params, *argument, test, *by_default, None);
        let Some(holds) = holds else {
            // Nothing settled it, and the call is still one of the two branches -- each read *for
            // this call*, which is what the declaration's own union cannot do: `tap($repository,
            // $maybe)` is a `HigherOrderTapProxy` or the `Repository` it was handed, where the
            // declaration says `TValue`, a template it can only stand in for with `mixed`. A branch
            // the call cannot fill leaves the declaration to answer, as before.
            //
            // Both, and not the else branch alone: that read holds for `reset`, whose else is
            // `V|false` and already admits everything, and it is wrong for `array_first`, whose
            // else is a bare `null` -- answering it said the array is empty on every call with no
            // guard above it. A branch that is only the absence goes second, so the pair reads as
            // the other one made nullable.
            // Only the runtime's own functions, and only a test telling a string from an array --
            // `($subject is string ? string|null : array<K, string>|null)` is how every replace
            // function is declared, in one spelling or the other, and the family PHPStan's own
            // extensions give a benevolent union for a `mixed` subject. A project's function
            // declared the same way is a plain union there, and here. A test on a flag or on null keeps both branches as claims:
            // `json_encode($data, $flags)` with flags nothing knows is `string|false` there too,
            // and the false is a finding.
            let asks_for_an_array = matches!(
                test,
                phrost_sema::ConditionTest::OfKind(BuiltinTy::Array | BuiltinTy::String)
            );
            // A union with a `mixed` in it is no better known: `@return mixed|SettingService`
            // keeps the class beside the `mixed`, and the subject was still anything at all.
            let unknown = internal
                && asks_for_an_array
                && match self.argument_held(at, params, *argument) {
                    None => true,
                    Some(held) => {
                        self.kind_of_held(at.hir, &held) == Some(BuiltinTy::Mixed)
                            || self.union_operands(at.offset, at.hir, &held).is_some_and(
                                |operands| {
                                    operands.iter().any(|operand| {
                                        self.kind_of_held(at.hir, &operand.held)
                                            == Some(BuiltinTy::Mixed)
                                    })
                                },
                            )
                    }
                };
            return Some(
                match (unknown, Settled::of(vec![then.clone(), otherwise.clone()])) {
                    (true, Settled::Any(branches)) => Settled::Unknown(branches),
                    (_, settled) => settled,
                },
            );
        };
        Some(Settled::One(match holds {
            true => then.clone(),
            false => otherwise.clone(),
        }))
    }

    /// `Some(false)` when a value of several kinds can be none of them `kind`: `string|false` is no
    /// array, whichever it is.
    ///
    /// Several kinds answer no single kind, and so settled no kind test at all -- which is right
    /// for asking whether the value *is* one, and wrong for asking whether it *can* be. Every
    /// replace function tests its subject this way, and `str_replace('%feed%', $feed, $permalink)`
    /// over a `string|false` read as `string|array`, which is not something PHP can return for it.
    ///
    /// Only kinds that are never the one tested: a `callable` may be a string or an array, an
    /// `iterable` an array, a `scalar`-ish operand that names nothing a string, and any of those
    /// leaves the test unsettled.
    fn no_operand_is(
        &self,
        at: &CallFacts<'_>,
        held: &Held,
        kind: phrost_model::BuiltinTy,
    ) -> Option<bool> {
        use phrost_model::BuiltinTy as B;
        let never_it = |found: B| match kind {
            B::Array => matches!(
                found,
                B::Int
                    | B::Float
                    | B::String
                    | B::Bool
                    | B::True
                    | B::False
                    | B::Null
                    | B::Object
                    | B::Resource
            ),
            B::String => matches!(
                found,
                B::Int
                    | B::Float
                    | B::Array
                    | B::Bool
                    | B::True
                    | B::False
                    | B::Null
                    | B::Object
                    | B::Resource
            ),
            _ => false,
        };
        let operands = self.union_operands(at.offset, at.hir, held)?;
        operands
            .iter()
            .all(|operand| operand.kind.is_some_and(never_it))
            .then_some(false)
    }

    /// The branches a chain picks for this call: the first link whose test holds, the last branch
    /// when every link passes on, and the absence beside either where a link that would only have
    /// given the absence could not be settled.
    ///
    /// A link the call does not settle is asked again of each part of its argument -- see
    /// [`Self::chain_split`] -- and anything still unsettled after that settles nothing, for the
    /// reason `settled_branch` gives.
    pub(crate) fn chain_settled(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        cases: &[phrost_sema::TestCase],
        otherwise: &phrost_sema::ReturnBranch,
        narrowed: Option<(u16, &Held)>,
    ) -> Option<Vec<phrost_sema::ReturnBranch>> {
        let mut absent = Vec::new();
        for (link, case) in cases.iter().enumerate() {
            match self.test_holds(
                at,
                params,
                case.argument,
                &case.test,
                case.by_default,
                narrowed,
            ) {
                Some(holds) if holds != case.negated => {
                    return Some([case.then.clone()].into_iter().chain(absent).collect());
                }
                Some(_) => continue,
                None if self.is_the_absence(&case.then) => absent.push(case.then.clone()),
                // A test for something in the value answers only yes -- nothing proving it
                // non-empty is not evidence that it is empty -- so an unproven one is either branch:
                // its own, or whatever the rest of the chain settles. `reset()` is
                // `($array is non-empty-list ? V : ($array is non-empty-array ? V : V|false))`, and
                // an array nothing proves filled is `V|false` through both links, where refusing
                // the chain read the declaration's `mixed`. The same for a string's contents:
                // `pathinfo($path)` is `($path is non-empty-string ? array{dirname: ...} :
                // array{dirname?: ...})` once its flags are settled, and a `string` nothing proves
                // filled is either shape -- refusing the link brought back the `string` the flags
                // had already ruled out.
                None if matches!(
                    case.test,
                    phrost_sema::ConditionTest::NonEmpty
                        | phrost_sema::ConditionTest::NonEmptyString
                        | phrost_sema::ConditionTest::NonFalsyString
                ) && !case.negated =>
                {
                    let mut picked = vec![case.then.clone()];
                    picked.extend(self.chain_settled(
                        at,
                        params,
                        &cases[link + 1..],
                        otherwise,
                        narrowed,
                    )?);
                    picked.extend(absent);
                    return Some(picked);
                }
                None if narrowed.is_none() => {
                    let mut picked =
                        self.chain_split(at, params, &cases[link..], otherwise, case.argument)?;
                    picked.extend(absent);
                    return Some(picked);
                }
                None => return None,
            }
        }
        Some([otherwise.clone()].into_iter().chain(absent).collect())
    }

    /// A chain judged twice for an argument that may be null: once for its null and once for the
    /// rest.
    ///
    /// Eloquent's `find()` is `($key is Model ? TModel|null : ($key is (Arrayable|array) ? static :
    /// TModel|null))`, and a `?User` passed there is a `User` or a null -- which the first test
    /// answers yes for one and no for the other, so it settles nothing whole. But each part settles
    /// every link: the `User` is a model, and the null is neither a model nor a list of keys. The
    /// second test sees only what the first left, which is the null; judged against the whole
    /// argument instead it took the `User` for an `Arrayable` and put the collection in the answer.
    /// PHPStan 2.2.15 had exactly that bug (phpstan-src#6586).
    ///
    /// The null and the rest only, not every operand of a union. Split by operand, `wp_unslash()`
    /// handed a superglobal's `string|array` back as exactly that, and measured: 133 WordPress
    /// findings, the ones `settled_branch` records the declaration's `mixed` keeping out. A null is
    /// the one part a parameter is so often written to take beside the value it is about.
    ///
    /// One level: a part that still settles nothing settles nothing for the call.
    fn chain_split(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        cases: &[phrost_sema::TestCase],
        otherwise: &phrost_sema::ReturnBranch,
        argument: u16,
    ) -> Option<Vec<phrost_sema::ReturnBranch>> {
        let held = self.argument_held(at, params, argument)?;
        if !self.takes_a_null_off(&held) {
            return None;
        }
        let parts = [self.without_null(held)?, Held::Builtin(BuiltinTy::Null)];
        let mut picked: Vec<phrost_sema::ReturnBranch> = Vec::new();
        for part in &parts {
            for branch in
                self.chain_settled(at, params, cases, otherwise, Some((argument, part)))?
            {
                if !picked.contains(&branch) {
                    picked.push(branch);
                }
            }
        }
        Some(picked)
    }

    /// Whether a branch is nothing but `null` -- the one branch whose union with another says only
    /// that the other may be absent.
    fn is_the_absence(&self, branch: &phrost_sema::ReturnBranch) -> bool {
        matches!(
            branch,
            phrost_sema::ReturnBranch::Ty(ty)
                if matches!(
                    self.skeleton.types().get(*ty),
                    phrost_ty::TypeRef::Builtin(BuiltinTy::Null)
                )
        )
    }

    /// Whether one condition test holds for a call: `Some` when the call settles it either way,
    /// `None` when nothing it wrote does. Shared by a conditional and by every link of a chain, so a
    /// test reads the same wherever it is written.
    pub(crate) fn test_holds(
        &self,
        at: &CallFacts<'_>,
        params: &[phrost_sema::ParamRow],
        argument: u16,
        test: &phrost_sema::ConditionTest,
        by_default: Option<bool>,
        narrowed: Option<(u16, &Held)>,
    ) -> Option<bool> {
        // A constant of a class is read for its number and for nothing else: it may be an enum's
        // case, and for every other test what settles it is the argument's type, exactly as before
        // lowering kept it -- `domain(RouteDomain::Dashboard)` is an object and so no null.
        let without_class_constants;
        let at = match test {
            phrost_sema::ConditionTest::Number(_) | phrost_sema::ConditionTest::Mask(_) => at,
            _ if at.literals.iter().any(|literal| {
                literal.kind == phrost_hir::body::ArgumentLiteral::ClassConstant
            }) =>
            {
                without_class_constants = at
                    .literals
                    .iter()
                    .filter(|literal| {
                        literal.kind != phrost_hir::body::ArgumentLiteral::ClassConstant
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                &CallFacts {
                    literals: &without_class_constants,
                    ..*at
                }
            }
            _ => at,
        };
        // What the argument is: resolved off the call, or -- inside a chain judging one part of it at
        // a time -- the part being judged. See [`Self::chain_split`].
        let held_of = || match narrowed {
            Some((position, held)) if position == argument => Some(held.clone()),
            _ => self.argument_held(at, params, argument),
        };
        // How many arguments the call wrote says which sort of nothing an absent one was: a count
        // short of the position is a parameter left out, and the declaration's own default answers
        // for it. Anything else is an argument this cannot read, which settles nothing.
        let defaulted = || match at.arity() {
            Some(count) if count <= argument => {
                by_default.or_else(|| self.named_default_satisfies(at, params, argument, test))
            }
            _ => None,
        };
        // A string test reads the string the way a chain of them does -- the constant a call wrote
        // stands for its value, and so does the one a default names. `wpdb::get_results($query,
        // $output = OBJECT)` tests `$output is 'OBJECT'` in a chain, and nearly every call leaves
        // it out; reading only a literal default, the link settled nothing for all of them.
        if let phrost_sema::ConditionTest::Literal(wanted) = test
            && let Some(value) = self.string_passed_or_defaulted(at, params, argument)
        {
            return Some(value == wanted.as_str());
        }
        match test {
            // What sort of value the argument is takes *resolving* it rather than reading what was
            // written: `preg_replace($p, $r, $value)` decides on `$value`'s type, and a variable is
            // what nearly every real call passes there.
            phrost_sema::ConditionTest::OfKind(kind) => {
                match held_of() {
                    Some(held) => match self.kind_of_held(at.hir, &held) {
                        // `mixed` is the *absence* of a kind, not a kind that fails the test.
                        // Comparing it settles the else branch on a value nothing is known about --
                        // confidently, and usually wrongly. `array<string, mixed>` read out of a
                        // config array is how a real call reaches here.
                        Some(phrost_model::BuiltinTy::Mixed) => None,
                        Some(found) => Some(found == *kind),
                        None => self.no_operand_is(at, &held, *kind),
                    },
                    // Nothing to resolve, which for a reader that read the call out of text is not
                    // the same as nothing known: what it can read at all is a string -- a quoted
                    // literal or the class a `::class` names, both strings at runtime. Mockery's
                    // `expects('name')` is the shape, and `($something is string ? Expectation :
                    // HigherOrderMessage)` is what decides every `->with()` after it.
                    None => match at.written_string(argument) {
                        Some(_) => Some(*kind == phrost_model::BuiltinTy::String),
                        None => defaulted(),
                    },
                }
            }
            // A kind, or an instance of one class: `Arrayable|array`. Settled the way the kind is,
            // with an object asked whether its class is the one named -- and a scalar answering no
            // to both, which is the call nearly every `find($id)` makes.
            phrost_sema::ConditionTest::OfKindOrInstance { kind, class } => match held_of() {
                Some(held) => self.is_kind_or_instance(at, &held, *kind, *class),
                None => match at.written_string(argument) {
                    Some(_) => Some(*kind == phrost_model::BuiltinTy::String),
                    None => defaulted(),
                },
            },
            // Whether the argument holds anything, which no declared type says: an empty array is
            // falsy in PHP, so what settles it is whether a guard above the call proved the
            // argument truthy. `reset($rows)` under `if (empty($rows)) { return; }` cannot be the
            // `false` its signature admits.
            // Whether the argument holds nothing. For a variadic parameter the call answers it
            // both ways: anything written at or after the position fills it, and nothing written
            // leaves it empty -- unless what was written is a spread, which may itself be empty.
            // For any other parameter only a written literal settles it, or the default.
            phrost_sema::ConditionTest::Empty => match params.get(usize::from(argument)) {
                Some(param) if param.is_variadic => match at.arguments() {
                    Some(written) => {
                        let from = written.get(usize::from(argument)..).unwrap_or_default();
                        let spread = from.iter().any(|&written| {
                            matches!(
                                at.hir.expr(written),
                                phrost_hir::body::ExprData::Argument { spread: true, .. }
                            )
                        });
                        (!spread).then_some(from.is_empty())
                    }
                    None => at.arity().map(|count| count <= argument),
                },
                _ => match at.written_argument(params, argument) {
                    Some(written) => match at.hir.expr(written) {
                        phrost_hir::body::ExprData::ArrayLiteral { elements, .. } => {
                            match at.hir.expr_list(*elements) {
                                [] => Some(true),
                                _ => holds_an_element(at.hir, written).then_some(false),
                            }
                        }
                        _ => None,
                    },
                    None => defaulted(),
                },
            },
            phrost_sema::ConditionTest::NonEmpty => match at.written_argument(params, argument) {
                // The *then* branch only. Nothing proving the value truthy is not evidence that it
                // is empty, and settling the else branch on that is confidently wrong -- the same
                // trap the `mixed` arm above documents, arriving from the other side. An argument
                // left out is different: nothing was passed, and `by_default` answers for it.
                Some(written) => (phrost_body::value_path_of(at.hir, written)
                    .is_some_and(|path| self.proven_truthy(at.offset, at.hir, &path))
                    || held_of().is_some_and(|held| self.declared_non_empty(at.hir, &held)))
                .then_some(true),
                None => defaulted(),
            },
            // `null` written answers it, and so does a value whose type has no null in it: `tap($value,
            // function ($v) { ... })` passes a closure, and `($callback is null ? HigherOrderTapProxy
            // : TValue)` read only the keyword, so every tap with a callback settled nothing. A
            // value that admits null, or one nothing is known about, still settles nothing.
            phrost_sema::ConditionTest::Null => {
                if let Some(literal) = argument_for(at.literals, params, argument) {
                    return self.literal_satisfies(at.offset, literal, test);
                }
                match held_of() {
                    Some(held) => match self.kind_of_held(at.hir, &held)? {
                        BuiltinTy::Null => Some(true),
                        BuiltinTy::Mixed => None,
                        _ if self.takes_a_null_off(&held) => None,
                        _ => Some(false),
                    },
                    None => match at.written_string(argument) {
                        Some(_) => Some(false),
                        None => defaulted(),
                    },
                }
            }
            // A literal the call wrote answers by its text, and anything else by its form -- see
            // `string_test`.
            phrost_sema::ConditionTest::NonEmptyString
            | phrost_sema::ConditionTest::NonFalsyString => {
                let falsy_too = matches!(test, phrost_sema::ConditionTest::NonFalsyString);
                if let Some(literal) = argument_for(at.literals, params, argument) {
                    return self.literal_satisfies(at.offset, literal, test);
                }
                match at.written_argument(params, argument) {
                    Some(written) => self.string_test_holds(at, written, falsy_too),
                    None => match at.written_string(argument) {
                        Some(written) => Some(string_holds(written, falsy_too)),
                        None => defaulted(),
                    },
                }
            }
            // A shape is read off the array the call wrote, or the one its variable was assigned.
            phrost_sema::ConditionTest::Shape {
                key,
                accepts,
                sealed,
            } => match at.written_argument(params, argument) {
                Some(written) => self.shape_test_holds(at, written, key, accepts, *sealed),
                None => defaulted(),
            },
            phrost_sema::ConditionTest::Scalar => match held_of() {
                Some(held) => self.is_scalar(at, &held),
                None => match argument_for(at.literals, params, argument) {
                    Some(literal) => self.literal_satisfies(at.offset, literal, test),
                    None => match at.written_string(argument) {
                        Some(_) => Some(true),
                        None => defaulted(),
                    },
                },
            },
            // An instance of a class, which only resolving the argument can say -- and a literal or a
            // string the scanner read is no object at all.
            phrost_sema::ConditionTest::Instance(class) => match held_of() {
                Some(held) => self.is_instance(at, &held, *class),
                None => match argument_for(at.literals, params, argument)
                    .map(|_| ())
                    .or_else(|| at.written_string(argument).map(|_| ()))
                {
                    Some(()) => Some(false),
                    None => defaulted(),
                },
            },
            _ => match argument_for(at.literals, params, argument) {
                Some(literal) => self.literal_satisfies(at.offset, literal, test),
                // The same string the `OfKind` arm reads, for the two tests a string can settle on
                // its own. Every other test needs a kind the scanner did not keep.
                None => match at.written_string(argument) {
                    Some(written) => match test {
                        phrost_sema::ConditionTest::Literal(wanted) => {
                            Some(written == wanted.as_str())
                        }
                        phrost_sema::ConditionTest::ClassString(bound) => {
                            self.names_a_class_of(at.offset, written, *bound)
                        }
                        _ => None,
                    },
                    None => defaulted(),
                },
            },
        }
    }

    /// Whether the value is known truthy here: a guard above this position proved it, or what was
    /// written into it says so by its form.
    ///
    /// Two searches, because a local's claims are ranked by `local_binding` and everything reached
    /// through a path is answered by the guard walk -- the same split every other reader of a
    /// narrowing makes. What both answer with is a `NotNull` that is *not* strict: `$x !== null`
    /// leaves a `0` and an `[]` behind it and only truthiness rules them out, which is the whole
    /// difference this asks about.
    ///
    /// The form is the other half, and the one no guard states: an array literal holding something
    /// is never empty. Laravel's `upsert` guards `empty($values)` and then, in a branch,
    /// `$values = [$values]` -- truthy on both paths, and asked only of the guard the branch's write
    /// withdrew every claim, so `array_first($values)` read as possibly null. Each write is asked
    /// where it was written and the path that skipped them where they had not yet happened, which is
    /// what each of them means.
    pub(crate) fn proven_truthy(
        &self,
        offset: phrost_model::TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
    ) -> bool {
        if let phrost_body::PathRoot::ArrayLiteral(literal) = path.root
            && path.steps.is_empty()
        {
            return holds_an_element(hir, literal);
        }
        let never = |hir: &FileHir, expr| self.call_never_returns(offset, hir, expr);
        let asserts = self.asserting();
        let (narrowed, written_at) = match &path.root {
            phrost_body::PathRoot::Local(name) if path.steps.is_empty() => {
                match phrost_body::local_binding(hir, offset, name.as_str(), &never, &asserts) {
                    Some(bound) => (bound.value, bound.written_at),
                    None => return false,
                }
            }
            _ => match phrost_body::narrowed_at(hir, offset, path, &never, &asserts) {
                Some(narrowed) => (narrowed, None),
                None => return false,
            },
        };
        // A literal is only as non-empty as it was written while nothing has had it since:
        // `array_pop($stack)` takes it by reference and empties it, and a binding is not withdrawn by
        // a call. Which parameters are by-reference is the callee's to say, so any call passing the
        // value after the write refuses the claim -- the one being settled starts at `offset` and is
        // not one of them.
        let untouched_since = |written: phrost_model::TextSize| {
            phrost_body::passed_to_any_call(hir, offset, path)
                .iter()
                .all(|passed| passed.at < written || passed.at >= offset)
        };
        let written_non_empty =
            |value: &phrost_body::ValuePath, at: phrost_model::TextSize| match value.root {
                phrost_body::PathRoot::ArrayLiteral(literal) if value.steps.is_empty() => {
                    holds_an_element(hir, literal) && untouched_since(at)
                }
                _ => self.proven_truthy(at, hir, value),
            };
        // `$models = [];` and then `$models[] = ...` that certainly ran: the literal is empty as
        // written and holds what went in since, so long as nothing took a slot out again.
        let filled_since = |at: phrost_model::TextSize| {
            let phrost_body::PathRoot::Local(name) = &path.root else {
                return false;
            };
            let fills = phrost_body::slots_filled_since(hir, offset, name.as_str(), at, &never);
            let removed = |fill: &phrost_body::SlotFill| {
                matches!(fill.slot, phrost_body::FilledSlot::Removed(_))
            };
            fills.iter().any(|fill| fill.certain && !removed(fill))
                && !fills.iter().any(removed)
                && untouched_since(at)
        };
        match &narrowed.root {
            phrost_body::PathRoot::NotNull { refused, .. } => refused.proves_truth(),
            phrost_body::PathRoot::ArrayLiteral(_) => {
                written_at.is_some_and(|at| written_non_empty(&narrowed, at) || filled_since(at))
            }

            phrost_body::PathRoot::MaybeWritten {
                writes,
                read,
                before,
                otherwise,
            } => {
                let skipped = match otherwise {
                    phrost_body::Otherwise::Impossible => true,
                    phrost_body::Otherwise::NotNull { refused } if refused.proves_truth() => true,
                    _ => self.proven_truthy(*before, hir, read),
                };
                skipped
                    && writes
                        .iter()
                        .all(|write| written_non_empty(&write.value, write.at))
            }
            _ => false,
        }
    }

    /// Whether a declared type rules the empty array out: a `non-empty-array` or `non-empty-list`,
    /// or a shape with a key it does not mark optional. `array{1: int, 2: int}` cannot be `[]`, and
    /// psl's own static-analysis fixture hands one to `first()` and reads the result as an `int`.
    ///
    /// Declared, and not a [`Held::Record`] built from a literal, although a literal is never empty
    /// as written: whether it is still holding something is a question about what has had it since,
    /// which [`Self::proven_truthy`] asks and a type cannot.
    pub(crate) fn declared_non_empty(&self, hir: &FileHir, held: &Held) -> bool {
        match held {
            Held::Written(id) => match hir.type_ref(*id) {
                phrost_hir::TypeRefData::Generic { non_empty, .. } => *non_empty,
                phrost_hir::TypeRefData::Shape { fields, .. } => {
                    hir.type_ref_list(*fields).iter().any(|field| {
                        matches!(
                            hir.type_ref(*field),
                            phrost_hir::TypeRefData::ShapeField {
                                optional: false,
                                ..
                            }
                        )
                    })
                }
                _ => false,
            },
            Held::Stored { ty, .. } => {
                let types = self.skeleton.types();
                matches!(
                    types.get(*ty),
                    phrost_ty::TypeRef::Generic {
                        non_empty: true,
                        ..
                    }
                ) || types
                    .shape_keys(*ty)
                    .iter()
                    .any(|(_, _, optional)| !optional)
            }
            Held::OneOf(operands) => {
                !operands.is_empty()
                    && operands
                        .iter()
                        .all(|operand| self.declared_non_empty(hir, operand))
            }
            _ => false,
        }
    }
}
