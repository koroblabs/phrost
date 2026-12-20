//! What binds a name in a scope without assigning it: a `global` import, a parameter, a `catch`,
//! a `foreach`, an annotation -- and every name the scope binds at a position.

use super::*;

impl Scope {
    /// What a `global $name;` in this scope imports, read off the file's own top level.
    ///
    /// `global $config;` binds the name to the *global* variable of that name, and in one file that
    /// is the one the script's top level wrote -- `$config = new Config();` in a bootstrap, read by
    /// every function below it. Without this the import bound a name that held nothing, so
    /// `$config->` inside the function offered nothing at all.
    ///
    /// The value is taken from the end of the file scope rather than from before the `global`: the
    /// function runs when it is called, which is after the whole script has been read, so a
    /// top-level assignment written below the function still reaches it.
    ///
    /// `None` for the file scope itself, where a `global` says nothing -- the name is already this
    /// scope's, and looking it up here would be the same search going round again.
    pub(super) fn imported_global(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
        never: crate::walk::NeverReturns<'_>,
        asserts: crate::walk::AssertsArguments<'_>,
    ) -> Option<LocalBinding> {
        if self.is_file_scope(hir) || !self.declares_global(hir, offset, name) {
            return None;
        }

        let file = Self::file_scope(hir)?;
        let end = hir.body(file.body()).range.end();
        // Ranked the way the in-scope search ranks them: whichever was written later wins, and an
        // annotation wins a tie because it is written precisely when the assignment's own type is
        // not what the author means.
        let assigned = file.assignment_before(hir, end, name, never, asserts);
        let annotated = file.annotation_before(hir, end, name);
        let (at, value) = match (assigned, annotated) {
            (Some(assigned), Some(annotated)) => match annotated.0 >= assigned.0 {
                true => annotated,
                false => assigned,
            },
            (found, None) | (None, found) => found?,
        };

        Some(LocalBinding {
            value,
            kind: BindingKind::Declared,
            // Where the top level wrote it, not where the import reads it: the names inside the
            // value's path mean what they meant at file scope.
            written_at: Some(at),
        })
    }

    /// Whether a `global $name;` in this scope's own statements introduces the name before `offset`.
    pub(super) fn declares_global(&self, hir: &FileHir, offset: TextSize, name: &str) -> bool {
        hir.stmt_list(hir.body(self.body()).statements)
            .iter()
            .any(|&id| {
                let StmtData::Bind {
                    kind: BindKind::Global,
                    bindings,
                    range,
                } = hir.stmt(id)
                else {
                    return false;
                };
                range.end() <= offset
                    && hir
                        .expr_list(*bindings)
                        .iter()
                        .any(|&id| bound_by(hir, id).is_some_and(|b| b.name().as_str() == name))
            })
    }

    /// `Some(type)` when a parameter of this scope declares the name; the inner option is absent
    /// for an unannotated one, which still binds the name and so still stops the search. The third
    /// is a hint and a docblock naming classes beside it, for the view to choose between.
    pub(super) fn parameter(&self, hir: &FileHir, name: &str) -> Option<DeclaredParameter> {
        hir.param_list(self.params())
            .iter()
            .map(|&id| hir.param(id))
            .find(|param| param.name.as_str() == name)
            // Native first, then the docblock: on code that predates PHP's own types the docblock is
            // the only thing that says anything at all -- except over a bare `array`, where the two
            // are halves of one claim rather than competing ones.
            .map(|param| {
                let refined = phrost_hir::refined_type_ref(hir, param.type_ref, param.doc_type_ref);
                let subclassed = crate::documented::documented_subclasses(hir, param);
                (refined, param.is_variadic, subclassed)
            })
    }

    /// The type a `catch` clause gives its variable, when the offset is inside that clause's body.
    ///
    /// Scoped to the clause, unlike a parameter: `catch (Foo $e) {}` binds `$e` for the block, and
    /// treating it as a scope-wide binding would answer about it from code that runs before the try.
    pub(super) fn catch_binding(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
    ) -> Option<(TextSize, Option<phrost_hir::TypeRefId>)> {
        let mut found = None;
        visit_catches(hir, hir.body(self.body()).statements, &mut |hir, catch| {
            let data = hir.catch(catch);
            if !data.range.contains_inclusive(offset) {
                return;
            }
            if data
                .variable
                .as_ref()
                .is_some_and(|bound| bound.as_str() == name)
            {
                let _ = hir;
                let at = data
                    .variable_range
                    .map_or(data.range.start(), |range| range.start());
                found = Some((at, data.type_ref));
            }
        });
        found
    }

    /// The `foreach` that binds `name`, as the element of whatever it iterates.
    ///
    /// The most common way a local gets a type in real code, and the one that needs type arguments:
    /// `foreach ($this->all() as $one)` is the path to `all()` plus one element step. The key target
    /// binds too, and its type is not the element's -- so it binds the name without claiming to know
    /// what it holds.
    ///
    /// The **latest** loop at or before the offset, not the first one found. One function commonly
    /// binds the same name in several loops -- `$handler`, `$item`, `$row` -- and taking the first
    /// gave the whole method the first subject's element type: two loops over
    /// `LeaveHandler[]` and `EnterHandler[]` both read as `LeaveHandler`, so every call in the second
    /// loop's body was an `undefined-method`. Renaming one of the two variables made it go away,
    /// which is what made it look like a scoping rule rather than a bug.
    ///
    /// Position and nothing else, which is the same rule [`local_binding`] applies across the four
    /// kinds of binding, and it gets a nested loop right for free: an inner `foreach` is written
    /// after the outer one.
    pub(super) fn foreach_binding(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
    ) -> Option<(TextSize, ValuePath)> {
        // The path stays optional all the way through: a loop whose subject nothing can read still
        // *binds* the name, and falling back to an earlier loop there would answer with a type the
        // name does not have -- which is worse than answering nothing.
        if !crate::facts::BodyFacts::of(hir).foreach_may_bind(self.body(), name) {
            return None;
        }
        let mut best: Option<(TextSize, Option<ValuePath>)> = None;

        visit_foreach_bindings(
            hir,
            hir.body(self.body()).statements,
            offset,
            &mut |hir, binding| {
                let (subject, key, value, annotated, loop_range) = (
                    binding.subject,
                    binding.key,
                    binding.value,
                    binding.annotated,
                    binding.loop_range,
                );
                if let Some(key) = key
                    && bound_by(hir, key).is_some_and(|bound| binds_whole(bound, name))
                {
                    let at = hir.expr(key).range().start();
                    if best.as_ref().is_none_or(|(previous, _)| *previous <= at) {
                        best = Some((
                            at,
                            path_of(hir, subject).map(|mut path| {
                                path.steps.push(PathStep::IterationKey);
                                path
                            }),
                        ));
                    }
                    return;
                }
                // A destructuring target -- `foreach ($pairs as [$name, $count])` -- reads the
                // slot off the *element*, which is right exactly when the element states its slots:
                // `@return list<array{0: Row, 1: string}>` says what each pass holds, and the shape
                // travels.
                //
                // Not for a subject written as a literal of rows, which is where this was refused
                // before and the refusal was right: such a literal has one element type for all its
                // rows, so a slot of it is the union of every row's -- wider than the truth, and a
                // union carrying an alternative a parameter refuses reports code that passes the one
                // that fits. Measured then at one finding each way and two wrong calls on a test
                // table, which is what the narrower rule keeps out.
                if !matches!(hir.expr(subject), ExprData::ArrayLiteral { .. })
                    && let Some(slot) = destructured_slot(hir, value, name)
                {
                    let at = hir.expr(value).range().start();
                    if best.as_ref().is_some_and(|(previous, _)| *previous > at) {
                        return;
                    }
                    let held = match annotated {
                        Some(annotated) => Some(ValuePath::of(PathRoot::Written(annotated))),
                        None => path_of(hir, subject).map(|mut path| {
                            // Iteration names no slot, and then the destructuring names one per key.
                            path.steps.push(PathStep::Element(None));
                            path.steps.extend(slot.into_iter().map(|key| {
                                PathStep::Element(Some(crate::path::ElementKey::Literal(key)))
                            }));
                            path
                        }),
                    };
                    best = Some((at, held));
                    return;
                }
                if bound_by(hir, value).is_some_and(|bound| binds_whole(bound, name)) {
                    let at = hir.expr(value).range().start();
                    if best.as_ref().is_some_and(|(previous, _)| *previous > at) {
                        return;
                    }
                    // A `@var` above the loop wins over what the subject says its elements are, for
                    // the same reason it wins above an assignment: it is written *because* the
                    // inferred type is too general, and there is nothing else it could mean.
                    let held = match annotated {
                        Some(annotated) => Some(ValuePath::of(PathRoot::Written(annotated))),
                        None => path_of(hir, subject).map(|mut path| {
                            // Iteration names no slot: every pass is a different one.
                            path.steps.push(PathStep::Element(None));
                            path
                        }),
                    };
                    best = Some((
                        at,
                        held.zip(bound_by(hir, value)).map(|(held, bound)| {
                            after_the_loop(held, at, loop_range, offset, bound.name().clone())
                        }),
                    ));
                }
            },
        );

        best.and_then(|(at, value)| value.map(|value| (at, value)))
    }

    /// Where a `foreach` in this scope binds `name`, whether or not its subject can be read.
    ///
    /// [`Self::foreach_binding`] answers `None` when nothing says what the loop iterates, because
    /// there is no *value* to hand back -- and the question here is a different one: the loop still
    /// rebinds the name on every pass, which is what kills a write carried round from the pass
    /// before. Reading the binding's position off the other function would have made that kill
    /// depend on the subject being typed, and a closure parameter with no type is exactly where it
    /// is not.
    pub(crate) fn foreach_binds(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
    ) -> Option<TextSize> {
        if !crate::facts::BodyFacts::of(hir).foreach_may_bind(self.body(), name) {
            return None;
        }
        let mut best: Option<TextSize> = None;
        visit_foreach_bindings(
            hir,
            hir.body(self.body()).statements,
            offset,
            &mut |hir, binding| {
                for bound in [binding.key, Some(binding.value)].into_iter().flatten() {
                    if bound_by(hir, bound).is_some_and(|bound| bound.name().as_str() == name) {
                        let at = hir.expr(bound).range().start();
                        if best.is_none_or(|previous| previous <= at) {
                            best = Some(at);
                        }
                    }
                }
            },
        );
        best
    }

    /// The last assignment to `name` written before `offset` in this scope.
    ///
    /// Textual order, not execution order -- see [`local_value`](crate::local_value). Assignments
    /// inside nested closures belong to those scopes and are not considered here.
    /// The last `/** @var T $name */` written at or before `offset` in this scope.
    ///
    /// A statement walk like the others, so it is found wherever it is written -- inside an `if`, a
    /// loop, a `try` -- and PHP has no block scope for a variable, so position is the whole rule.
    pub(super) fn annotation_before(
        &self,
        hir: &FileHir,
        offset: TextSize,
        name: &str,
    ) -> Option<(TextSize, ValuePath)> {
        let mut best: Option<(TextSize, ValuePath)> = None;

        // From the body's own list rather than a walk of its statements, in the walk's order.
        for (annotated, start, ty) in crate::facts::BodyFacts::of(hir).annotations(self.body()) {
            if *start > offset || annotated.as_str() != name {
                continue;
            }
            if best.as_ref().is_none_or(|(at, _)| *at <= *start) {
                best = Some((*start, ValuePath::of(PathRoot::Written(*ty))));
            }
        }

        // An annotation written above an assignment to the same name is about what the assignment
        // *produces*. Inside that assignment's own right-hand side the name still holds what it held
        // before: `/** @var UserInterface $user */ $user = $storage->load($user);` passes the
        // parameter's `?int`, and reading it as the annotated class silenced the null PHPStan
        // reports there.
        let (at, _) = best.as_ref()?;
        if Self::inside_an_assignment_to(hir, offset, name, *at) {
            return None;
        }
        best
    }

    /// Names this scope binds by assignment, by `catch`, or by `use (...)`, before `offset`.
    ///
    /// A `foreach` target counts too: `foreach ($items as $item)` is where `$item` comes from, and
    /// leaving it out would mean the most common loop variable in PHP never being offered.
    pub(super) fn bound_names(&self, hir: &FileHir, offset: TextSize, names: &mut Vec<Name>) {
        if let ScopeKind::Closure { captures } = self.kind() {
            for &id in hir.expr_list(*captures) {
                // `use (&$found)` binds inside the closure exactly as `use ($found)` does -- what
                // the `&` changes is who else sees the writes.
                if let Some(name) = Scope::captured(hir, id) {
                    push_unique(names, name.clone());
                }
            }
        }

        visit_statements(
            hir,
            hir.body(self.body()).statements,
            &mut |hir, expr| match hir.expr(expr) {
                ExprData::Assign { target, range, .. } if range.end() <= offset => {
                    match bound_by(hir, *target) {
                        Some(bound) => push_unique(names, bound.name().clone()),
                        None => destructured_names(hir, *target, &mut |name| {
                            push_unique(names, name.clone());
                        }),
                    }
                }
                // `preg_match($p, $s, $matches)` -- see `argument_bindings`.
                data if data.range().end() <= offset => {
                    argument_bindings(hir, expr, &mut |name, _| push_unique(names, name.clone()));
                }
                _ => {}
            },
        );

        visit_foreach_targets(
            hir,
            hir.body(self.body()).statements,
            offset,
            &mut |hir, expr| match bound_by(hir, expr) {
                Some(bound) => push_unique(names, bound.name().clone()),
                // `foreach ($rows as [$id, $label])`, the same shape as an assignment's.
                None => destructured_names(hir, expr, &mut |name| {
                    push_unique(names, name.clone());
                }),
            },
        );

        // `static $x;` and `global $x;` put a name in scope without writing to it, which is the
        // one shape none of the searches above can see.
        for &id in hir.stmt_list(hir.body(self.body()).statements) {
            let StmtData::Bind {
                bindings, range, ..
            } = hir.stmt(id)
            else {
                continue;
            };
            if range.end() > offset {
                continue;
            }
            for &binding in hir.expr_list(*bindings) {
                if let Some(bound) = bound_by(hir, binding) {
                    push_unique(names, bound.name().clone());
                }
            }
        }

        // `/** @var T $x */` names a variable without writing to it either. Usually the statement
        // below the annotation writes the name too and one of the searches above already found it;
        // where error recovery dropped that statement the annotation is the only place the name is
        // written at all, and that is exactly the buffer someone is typing into.
        //
        // A walk rather than the top-level list above, matching `annotation_before`: PHP has no
        // block scope, so one written inside an `if` still names the variable after it.
        crate::walk::visit_every_statement(
            hir,
            hir.body(self.body()).statements,
            &mut |hir, id| {
                let StmtData::Annotation { name, range, .. } = hir.stmt(id) else {
                    return;
                };
                if range.start() <= offset {
                    push_unique(names, name.clone());
                }
            },
        );

        visit_catches(hir, hir.body(self.body()).statements, &mut |hir, catch| {
            let data = hir.catch(catch);
            if data.range.contains_inclusive(offset)
                && let Some(bound) = &data.variable
            {
                let _ = hir;
                push_unique(names, bound.clone());
            }
        });
    }
}
