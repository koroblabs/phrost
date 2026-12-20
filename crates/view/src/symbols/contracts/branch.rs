//! What one branch of a conditional return type holds for a given call.

use super::*;

impl IndexView<'_> {
    /// What one branch of a conditional return type holds.
    pub(crate) fn held_of_branch(
        &self,
        at: &CallFacts<'_>,
        branch: phrost_sema::ReturnBranch,
        params: &[phrost_sema::ParamRow],
        scope: Option<RelativeScope>,
    ) -> Option<Held> {
        match branch {
            // A written type, and one more thing it can be: a template the *declaring class*
            // supplies. `@return TDefault|TInput` lowers `TInput` to a name like any other, and what
            // it means is whatever the receiver was written with -- which is the half the contract
            // reader could not see until [`CallFacts::receiver`] existed.
            phrost_sema::ReturnBranch::Ty(ty) => {
                if let Some(supplied) = self.supplied_for_branch(at, &scope, ty) {
                    return Some(supplied);
                }
                // A name nothing declares and nothing supplied is a template the receiver was
                // written without -- `$request->request` is a plain `InputBag` where `$request->query`
                // is an `InputBag<string>`. Answering it as written puts a variable called `TInput` in
                // a tooltip; declining lets the declared return stand, which is a real type.
                self.names_something_real(ty)
                    .then_some(Held::Stored { ty, scope })
            }
            // The branch is a `@template` and the call names the class -- the same claim
            // `ReturnsArgumentClass` makes, for one branch of two.
            //
            // Read off the call's literals, or off the text for a call the completion chain scanned
            // -- which has none, and was answered by the test above and then left with a template it
            // could not fill: `$container->make(Repo::class)->` offered nothing where goto answered.
            phrost_sema::ReturnBranch::ArgumentClass(position) => {
                let literals = arguments_from(at.literals, params, position)
                    .into_iter()
                    .filter(|argument| argument.kind == phrost_hir::body::ArgumentLiteral::Text)
                    .map(|argument| argument.value.as_str());
                let named = literals
                    .chain(at.written_strings_from(params, position))
                    .filter_map(|written| self.written_class(at.offset, written))
                    .map(Held::Class)
                    .collect::<Vec<_>>();
                // One of them for an ordinary parameter; one *or* another for a variadic, which is
                // what `bar(A::class, B::class)` says its result is.
                (!named.is_empty()).then(|| Self::one_of(named))
            }
            // The branch is a `@template` the declaration bound to a parameter's own type, so
            // whatever was passed is what comes back. The plainest generic there is.
            phrost_sema::ReturnBranch::ArgumentType {
                parameter,
                absent,
                evaluated,
            } => {
                // A parameter taking the value *or a callable producing it* -- `T|(\Closure(): T)`
                // -- evaluates a closure it is handed, so what arrives is the closure's result.
                let producer = evaluated;
                // A value that may be a closure the callee calls, whose result nothing here can
                // name: `value($view)` on a `\Closure|string $view`. The branch then answers
                // nothing rather than the closure itself.
                let mut unknowable = false;
                let written = at.written_arguments_from(params, parameter);
                // Several arguments from this one on, which the branch reads as either of them
                // and the callee combines: `array_merge(['required' => $flag], $options)`, and
                // `array_replace_recursive($defaults, $options, $query)` whose first parameter is
                // not even variadic. A record weakened to a table there said every string key held
                // what the defaults put under one of them, and `$options['exchange']` read as a
                // `string|int` no array parameter takes. A bare `array` says nothing wrong.
                let combined =
                    written.len() > 1 || self.combined_with_another(at, params, parameter);
                let passed = written
                    .into_iter()
                    .filter_map(|(written, spread)| {
                        if producer
                            && !spread
                            && matches!(
                                at.hir.expr(written),
                                phrost_hir::body::ExprData::Closure { .. }
                            )
                        {
                            return self.callback_held(at, written);
                        }
                        let path = phrost_body::value_path_of(at.hir, written)?;
                        let held =
                            self.resolve_path(at.offset, at.hir, &path, at.budget.checked_sub(1)?)?;
                        // `...$groups` hands over each group, so the argument is one of them.
                        let held = match spread {
                            true => self.element_of_held(at.offset, at.hir, &held)?,
                            false => held,
                        };
                        if producer && self.may_be_called(at, &held) {
                            // What calling it gives, where its type says; otherwise nothing can.
                            let invoked = self.invoked_return(at.hir, &held);
                            unknowable |= invoked.is_none();
                            return invoked;
                        }
                        // A record does not survive being passed somewhere. What comes back is
                        // whatever the function made of the argument, and a shape names exactly the
                        // keys that are in there -- too precise a claim to carry across a call that
                        // may have put more in. `array_merge(['modern' => '', 'fresh' => ''],
                        // $colors)` is the case: the first argument is a sort-order skeleton of
                        // empty strings, the second is a map of objects, and reading the result as
                        // the skeleton reported every property taken off the loop below as a
                        // property of a string. Four findings on WordPress, all wrong.
                        //
                        // Weakened rather than refused, to what the shape says about every slot
                        // at once: the keys it is written with and the values it holds. That is
                        // still true of the result and is not the skeleton -- `array_merge`'s
                        // first argument above is an `array<string, string>` beside the second's
                        // objects, so the loop's element is either. Weakened all the way to
                        // `array`, `keep([$a, $b])` on a `@param array<K, V>` handing back
                        // `array<K, V>` lost both templates, where PHPStan reads `array<0|1, A>`.
                        //
                        // Only for one argument into a parameter that is a container. One
                        // declared as a template outright may be bound by something else as well:
                        // `array_reduce($rows, $fn, [])` hands back its `TReturn`, which the
                        // callback grows, and the `[]` it starts from is no claim about the end.
                        let held = match held {
                            Held::Record(_)
                                if !combined && self.is_a_container(at, params, parameter) =>
                            {
                                self.uniform_container_of(at, &held)
                            }
                            Held::Record(_) => Held::Builtin(phrost_model::BuiltinTy::Array),
                            held => held,
                        };
                        // What the parameter's native type refuses never arrives: PHP throws a
                        // `TypeError` first, so what comes back is the rest of the argument.
                        // `array_merge([], $parts)` with `$parts` a `list<string>|false` is an
                        // array of strings and a `false` passed where an array is taken -- which
                        // the argument check reports, and which used to be reported a second time
                        // as a `false` the result might be. The native hint only: a `@param T`
                        // is a template, and refuses nothing.
                        self.what_the_parameter_takes(at, params, parameter, held)
                    })
                    .collect::<Vec<_>>();
                if unknowable {
                    return None;
                }
                match passed.is_empty() {
                    // The call left it out, so what the *declaration* puts there is what arrives:
                    // `get('token')` on `get($key, mixed $default = null)` is a `?string` where
                    // `get('token', '')` is a `string`. 62 of 67 calls on one real project.
                    true => absent.map(Held::Builtin),
                    false => Some(Self::one_of(passed)),
                }
            }
            // The branch is a `@template` the declaration bound to what a container parameter holds,
            // so the answer is the element of whatever was passed -- a type rather than a literal,
            // which is why this needs the call and not just its literals.
            phrost_sema::ReturnBranch::ArgumentElement { parameter, absent } => {
                let passed = self.argument_held(at, params, parameter)?;
                let element = self.value_contained(at.offset, at.hir, &passed)?;
                Some(beside_the_sentinel(element, absent))
            }
            // What names one slot of the argument, for the reason `ArgumentKeys` below gives: the
            // key follows from how the container was written, and `array_key_first` over an
            // `array<string, Row>` is a `string` the declaration could only call `K`.
            phrost_sema::ReturnBranch::ArgumentKey { parameter, absent } => {
                let passed = self.argument_held(at, params, parameter)?;
                let key = self.iteration_key_of_held(at.offset, at.hir, &passed)?;
                Some(beside_the_sentinel(key, absent))
            }
            // The same element, handed back in a container -- `array_values($rows)` is a list of
            // whatever `$rows` held, and the branches disagreed only about how it is keyed.
            //
            // Keyed as the argument was, where a branch keeps its keys: `array_reverse` or
            // `array_map` over an `array<string, int>` is keyed by strings, and read as a list every
            // key was an `int` -- so `foreach (array_reverse($scores) as $name => $score)` handed a
            // string parameter an integer it never holds. A list argument is keyed by `int` either
            // way, and one whose keys nothing states stays the list it was read as.
            phrost_sema::ReturnBranch::ArgumentElements { parameter, keyed } => {
                let passed = self.argument_held(at, params, parameter)?;
                let element = self.value_contained(at.offset, at.hir, &passed)?;
                let key = keyed
                    .then(|| self.iteration_key_of_held(at.offset, at.hir, &passed))
                    .flatten()
                    .filter(|key| {
                        self.kind_of_held(at.hir, key) != Some(phrost_model::BuiltinTy::Int)
                    });
                Some(match key {
                    Some(key) => Held::MapOf {
                        key: Box::new(key),
                        value: Box::new(element),
                    },
                    None => Held::ListOf(Box::new(element)),
                })
            }
            // Whatever was passed, in a container: `array_fill(0, 3, 'value')` is a list of strings.
            // Read exactly as the bare template is, so a spread, a record and a left-out argument
            // mean here what they mean there -- and never as a producer, which lowering refused.
            phrost_sema::ReturnBranch::ArgumentTypes { parameter } => {
                let passed = self.held_of_branch(
                    at,
                    phrost_sema::ReturnBranch::ArgumentType {
                        parameter,
                        absent: None,
                        evaluated: false,
                    },
                    params,
                    scope,
                )?;
                Some(Held::ListOf(Box::new(passed)))
            }
            // Keyed by what one argument holds and holding what the other does. Where the keys
            // argument says nothing about its elements, the key is what any key is -- an
            // `int|string` -- and not the `int` a list would answer, which is the one thing a table
            // of names is not.
            //
            // Every slot of the keys argument at once, so a literal list of names keys the result by
            // what the names are: `array_combine(['plus', 'minus'], $sizes)` asked only for a
            // uniform element, which a record does not have, and answered any key.
            phrost_sema::ReturnBranch::CombinedElements { keys, values } => {
                let passed = self.argument_held(at, params, values)?;
                let value = self.value_contained(at.offset, at.hir, &passed)?;
                Some(Held::MapOf {
                    key: Box::new(self.keyed_by_what_holds(at, params, keys, false)),
                    value: Box::new(value),
                })
            }
            // Keyed the same way, holding whatever the other argument was: `array_fill_keys($names,
            // 0)` is a table of names to `int`.
            phrost_sema::ReturnBranch::KeyedTypes { keys, value } => {
                let value = self.held_of_branch(
                    at,
                    phrost_sema::ReturnBranch::ArgumentType {
                        parameter: value,
                        absent: None,
                        evaluated: false,
                    },
                    params,
                    scope,
                )?;
                Some(Held::MapOf {
                    key: Box::new(self.keyed_by_what_holds(at, params, keys, false)),
                    value: Box::new(value),
                })
            }
            // Keyed by what the argument holds and holding what named it: `array_flip` over a list
            // of names is a table of names to `int`, and over an `array<string, int>` the other way
            // round. A key nothing reads off the argument is any key.
            phrost_sema::ReturnBranch::FlippedElements { parameter } => {
                let passed = self.argument_held(at, params, parameter);
                let value = passed
                    .as_ref()
                    .and_then(|passed| self.iteration_key_of_held(at.offset, at.hir, passed))
                    .unwrap_or_else(Self::any_key);
                Some(Held::MapOf {
                    key: Box::new(self.keyed_by_what_holds(at, params, parameter, true)),
                    value: Box::new(value),
                })
            }
            // A container of what *names each slot* of the argument, which is a different question
            // from what it holds: `array_keys` over a `list<Row>` is a list of `int` and over an
            // `array<string, Row>` a list of `string`, and neither is written in an argument the
            // template could bind. The same question `foreach ($x as $k)` asks.
            phrost_sema::ReturnBranch::ArgumentKeys { parameter } => {
                let passed = self.argument_held(at, params, parameter)?;
                let key = self.iteration_key_of_held(at.offset, at.hir, &passed)?;
                Some(Held::ListOf(Box::new(key)))
            }
            // Keyed the way the argument was, holding what the declaration says. A key nothing
            // reads off the argument is any key, which is what `K of array-key` promises.
            phrost_sema::ReturnBranch::ArgumentKeyed {
                parameter,
                value,
                absent,
            } => {
                let key = self
                    .argument_held(at, params, parameter)
                    .and_then(|passed| self.iteration_key_of_held(at.offset, at.hir, &passed))
                    .unwrap_or_else(|| {
                        Self::one_of(vec![
                            Held::Builtin(phrost_model::BuiltinTy::Int),
                            Held::Builtin(phrost_model::BuiltinTy::String),
                        ])
                    });
                let keyed = Held::MapOf {
                    key: Box::new(key),
                    value: Box::new(Held::Stored { ty: value, scope }),
                };
                Some(beside_the_sentinel(keyed, absent))
            }
            phrost_sema::ReturnBranch::ArgumentColumn { parameter, column } => Some(Held::ListOf(
                Box::new(self.column_of(at, params, parameter, column)?),
            )),
            // A container of what the callback gives back. Read off the closure written at the call,
            // because that is the only place the type appears: `array_map` says its result is made
            // of `U` and nothing in the declaration can say what `U` is.
            //
            // Keyed as the mapped array was, where a branch keeps its keys and the call mapped that
            // array alone -- PHP renumbers when it is handed several, which `array_map`'s declaration
            // cannot say. A string-keyed array mapped and read as a list put an `int` in every
            // `foreach` key over the result.
            phrost_sema::ReturnBranch::CallbackResults {
                parameter,
                keyed_by,
            } => {
                let written = at.written_argument(params, parameter)?;
                let element = self.callback_held(at, written)?;
                let key = keyed_by
                    .filter(|&keys| {
                        at.arity() == Some(keys + 1)
                            && matches!(
                                at.written_arguments_from(params, keys).as_slice(),
                                [(_, false)]
                            )
                    })
                    .and_then(|keys| self.argument_held(at, params, keys))
                    .and_then(|passed| self.iteration_key_of_held(at.offset, at.hir, &passed))
                    .filter(|key| {
                        self.kind_of_held(at.hir, key) != Some(phrost_model::BuiltinTy::Int)
                    });
                Some(match key {
                    Some(key) => Held::MapOf {
                        key: Box::new(key),
                        value: Box::new(element),
                    },
                    None => Held::ListOf(Box::new(element)),
                })
            }
            // The same, handed back as itself: every `reduce` gives out what its callback produced.
            phrost_sema::ReturnBranch::CallbackResult { parameter } => {
                let written = at.written_argument(params, parameter)?;
                self.callback_held(at, written)
            }
            // A conditional slot, settled the way a conditional return is -- by the one reader of
            // a test, so a slot and a whole return cannot read `$groupBy is string` differently.
            // Unsettled, the slot is either branch; one that answers nothing leaves the slot
            // unfilled, which its template's bound then stands in for.
            phrost_sema::ReturnBranch::Conditional(conditional) => {
                let conditional = *conditional;
                match self.test_holds(
                    at,
                    params,
                    conditional.argument,
                    &conditional.test,
                    conditional.by_default,
                    None,
                ) {
                    Some(true) => self.held_of_branch(at, conditional.then, params, scope),
                    Some(false) => self.held_of_branch(at, conditional.otherwise, params, scope),
                    None => {
                        let then =
                            self.held_of_branch(at, conditional.then, params, scope.clone())?;
                        let otherwise =
                            self.held_of_branch(at, conditional.otherwise, params, scope)?;
                        Some(Self::one_of(vec![then, otherwise]))
                    }
                }
            }
            // Read by nothing, so the slot is left for its template's bound.
            phrost_sema::ReturnBranch::Unfilled => None,
            // A list of whatever the inner branch reads at this call.
            phrost_sema::ReturnBranch::ListOf(inner) => Some(Held::ListOf(Box::new(
                self.held_of_branch(at, *inner, params, scope)?,
            ))),
            // A union in a slot, every operand read at this call. One that answers nothing leaves
            // the slot to its bound: dropped, the union would be narrower than the truth.
            phrost_sema::ReturnBranch::OneOf(operands) => {
                let mut held = Vec::with_capacity(operands.len());
                for operand in operands.into_vec() {
                    held.push(self.held_of_branch(at, operand, params, scope.clone())?);
                }
                Some(Self::one_of(held))
            }
            // A class with arguments inside another's slot: `static<int, TValue>` for each group
            // of a `groupBy()`. The class under the call's scope, as the outer one is.
            phrost_sema::ReturnBranch::Applied { class, arguments } => {
                let filled = arguments
                    .into_vec()
                    .into_iter()
                    .map(|argument| self.held_of_branch(at, argument, params, scope.clone()))
                    .collect();
                let class = self
                    .class_location(self.class_of_stored(class, scope.as_ref())?.as_str())?
                    .fqn;
                self.applied_instance_of(class, filled)
            }
        }
    }
}
