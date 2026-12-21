//! The walk itself: the memo in front of it, and what a path's root holds.
//!
//! Every value in a body is a root plus the steps taken off it. This owns the first half -- the
//! match that turns each way a value can start into a type -- because that match is where a new
//! kind of root lands, and it must not be the same file as the walk over steps that a new kind of
//! *step* lands in. What happens after the root is [`super::steps`].

use phrost_body::PathRoot;
use phrost_hir::FileHir;
use phrost_model::{BuiltinTy, Name, TextSize};

use crate::SentinelReach;
use crate::{resolve::Held, view::IndexView};

mod inherited;
mod joins;
mod literals;
mod nulls;

/// How many entries of a list literal are read before the answer is the bare `array`.
///
/// A framework's render array is a literal with hundreds of entries, and every one of them would be
/// a full path resolution on the path a keystroke takes. Eight is past every list anybody writes by
/// hand and far short of a configuration array.
const LITERAL_ENTRIES: usize = 8;

impl IndexView<'_> {
    /// The type a value path ends at: its root, then every step applied in turn.
    ///
    /// Held as a type rather than a class, because a step can ask for an element: `array<Repo>` is
    /// not a class and a walker that only tracked classes would have nothing left to iterate.
    pub(crate) fn resolve_path(
        &self,
        offset: TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
        budget: u8,
    ) -> Option<Held> {
        // Keyed by the budget as well. A recursive call has spent some of it and can therefore reach
        // a different answer for the same path, so a budget-limited answer must never stand in for
        // the real one -- which is why this was once kept at full budget only. Keeping the budget in
        // the key keeps that promise and caches the rest: every chain below the top ran uncached,
        // so a value reached through a chain of locals was re-resolved from scratch at every read,
        // and WordPress's `class-wp-query.php` spent most of half a second doing it.
        let key = (offset, budget);
        // Not while a loop's pass is unrolled, in either direction: an answer reached there reads
        // the loop as not coming round, which is right for the pass and wrong for every other
        // reader -- and one remembered from outside would make the pass depend on which question
        // happened to be asked first.
        if self.unrolling_a_pass.get() {
            let held = self.resolve_path_uncached(offset, hir, path, budget);
            return held.map(|held| self.written_nullsafe(hir, path, held));
        }
        let known = self.resolved.borrow().get(&key).and_then(|answers| {
            answers
                .iter()
                .find(|(written, _)| written == path)
                .map(|(_, answer)| answer.clone())
        });
        if let Some((held, touched)) = known {
            // A remembered answer a contract changed is still one the caller's answer rests on.
            if touched {
                self.contract_applied.set(true);
            }
            return held.map(|held| self.written_nullsafe(hir, path, held));
        }

        // Borrowed and released around the call, which re-enters this method: holding it across
        // would be a panic the first time a path resolved through another path. The flag is taken
        // for this path alone and handed back to whatever encloses it.
        let enclosing = self.contract_applied.replace(false);
        let held = self.resolve_path_uncached(offset, hir, path, budget);
        let touched = self.contract_applied.get();
        self.contract_applied.set(enclosing || touched);
        self.resolved
            .borrow_mut()
            .entry(key)
            .or_default()
            .push((path.clone(), (held.clone(), touched)));
        held.map(|held| self.written_nullsafe(hir, path, held))
    }

    /// The null a `?->` puts on the whole expression.
    ///
    /// Applied here and stored nowhere, which is what the memo needs: the cache is keyed by the
    /// *slot*, and `$x?->y()` and `$x->y()` are one slot written two ways -- so the null belongs to
    /// the reading rather than to the value. `$a?->b()->c()` is still not at risk of calling on
    /// null, because PHP short-circuits the rest of the chain; what is at risk is whoever receives
    /// the expression, and that is exactly who holds this path.
    fn written_nullsafe(&self, hir: &FileHir, path: &phrost_body::ValuePath, held: Held) -> Held {
        if !path.may_be_absent {
            return held;
        }
        // `mixed` already admits null, and saying it twice makes a reader choose which half to
        // believe. Through `kind_of_held` rather than by matching the arm, because a builtin
        // arrives in three spellings and `Held::nullable`'s own fold knows only one of them -- a
        // `?mixed` reached a real report before this asked.
        match self.kind_of_held(hir, &held) {
            Some(phrost_model::BuiltinTy::Mixed) => held,
            _ => Self::nullable(held),
        }
    }

    fn resolve_path_uncached(
        &self,
        offset: TextSize,
        hir: &FileHir,
        path: &phrost_body::ValuePath,
        budget: u8,
    ) -> Option<Held> {
        // What the body settled about this value, which the declaration alone cannot say. Which
        // paths have a slot a guard can be written about is [`ValuePath::can_be_guarded`]'s
        // question; a bare local is not one, because its writes and narrowings are already ranked
        // against each other -- see `slot_value`.
        let settled = (path.can_be_guarded() && budget > 0)
            .then(|| {
                phrost_body::slot_value(
                    hir,
                    offset,
                    path,
                    &|hir, expr| self.call_never_returns(offset, hir, expr),
                    &self.asserting(),
                    &self.assigned_properties(hir),
                )
            })
            .flatten();

        // A guard replaces the declaration outright, for the reason it does for a local: the
        // declaration says what the value may be and the guard says what it is here.
        if let Some(settled) = &settled
            && settled.written_at.is_none()
            && let Some(held) = self.resolve_path(offset, hir, &settled.value, budget - 1)
        {
            return Some(held);
        }

        let held = match &path.root {
            PathRoot::Written(id) => Held::Written(*id),
            PathRoot::DocumentedParameter { native, doc } => Held::Written(
                match self.documents_subclasses(offset, hir, *native, *doc) {
                    true => *doc,
                    false => *native,
                },
            ),
            // The question `phrost_body` left open: a method parameter with no type of its own
            // holds whatever the declaration it overrides says about the same position.
            PathRoot::InheritedParameter { position } => {
                self.inherited_parameter(offset, *position)?
            }
            PathRoot::VariadicValues(id) => Held::ListOf(Box::new(Held::Written(*id))),
            PathRoot::Builtin(builtin) => Held::Builtin(*builtin),
            PathRoot::FunctionReturn {
                name,
                anchor,
                arguments,
                every_argument_written: _,
                call,
            } => {
                let location = self.resolve_name(
                    offset,
                    name.as_str(),
                    *anchor,
                    phrost_hir::ImportKind::Function,
                )?;
                // A conditional return type first: it is a claim about this call, and what the
                // declaration says on its own is the union of both branches.
                let at = crate::symbols::CallFacts {
                    offset,
                    hir,
                    literals: arguments,
                    call: *call,
                    budget,
                    // A root, so there is no receiver to have been written with arguments.
                    receiver: &[],
                    // The call is an expression here, so its own arguments are read.
                    written: None,
                };
                // Each answer is the arm's value rather than a `return`, which would skip the steps
                // written after the call: `app('redirect')->back()` read as the `Redirector`.
                if let Some(named) =
                    // A framework's container helper, whose argument is a key no declaration of it
                    // can read: `app('router')` is a `Router` because of what Laravel registered.
                    self.returned_from_function_argument(location.fqn.as_str(), arguments)
                {
                    named
                } else if let Some(narrowed) =
                    // A literal the caller wrote out, where the declaration's failure branch cannot
                    // be taken for it -- `strtotime('-25 days')`, and `strtotime("-$i months")` for
                    // an integer `$i`. Asked after the docblock's own conditional, which is the
                    // more specific claim where there is one.
                    self.narrowed_by_what_the_call_wrote(location.fqn.as_str(), &at)
                {
                    Held::Builtin(narrowed)
                } else if let Some(merged) =
                    // PHP's own rule for merging arrays whose keys are all written out, which no
                    // declaration can state. See `merged_records`.
                    budget.checked_sub(1).and_then(|budget| {
                        self.merged_records(offset, hir, location.fqn.as_str(), *call, budget)
                    })
                {
                    merged
                } else {
                    let returned =
                        match self.returned_by_function_contract(location.fqn.as_str(), &at) {
                            Some(settled) => settled,
                            None => Held::Stored {
                                ty: self.function_return(location.fqn.as_str())?,
                                // A free function has no enclosing class, so `self` and `static` cannot
                                // appear in what it returns.
                                scope: None,
                            },
                        };
                    // And PHP's own rule about what a filtering call leaves behind, which no
                    // declaration of it can state. See `filtered_elements`.
                    self.without_filtered_elements(
                        offset,
                        hir,
                        location.fqn.as_str(),
                        *call,
                        returned,
                    )
                }
            }
            // A `::` receiver, which may be written as an instance rather than as a name -- see
            // `class_of_scope`.
            PathRoot::Class(target) => match self.class_of_scope(offset, hir, *target) {
                Some(class) => Held::Class(class),
                // `Application::APPLICATION_TYPE[$type]::PARAGRAPH`: a table of classes read by key
                // names whichever class the key picks, which is each of them -- the reading
                // `new` gives the same value below, and never the ancestor they share.
                None => {
                    let classes = self.classes_a_value_names(hir, *target);
                    if classes.len() < 2 {
                        return None;
                    }
                    Self::one_of(classes.into_iter().map(Held::Class).collect())
                }
            },
            // A string, which is what it is at runtime and what every reader but one wants. The
            // exception reads the target off the root instead -- see `class_a_path_names`.
            //
            // Which string is known, though: a class's name is never empty and never `'0'`, and a
            // quoted literal says by its text -- see `quoted_string_holds`.
            PathRoot::ClassName(_) => Held::Builtin(BuiltinTy::NonFalsyString),
            // The value it spells, where lowering read one -- see `FileHir::value_written`.
            PathRoot::StringLiteral(literal) if let Some(value) = hir.value_written(*literal) => {
                Held::Written(value)
            }
            PathRoot::StringLiteral(literal) => Held::Builtin(match hir.expr(*literal) {
                phrost_hir::body::ExprData::Literal { range, .. } => {
                    self.literal_string_holds(offset, *range)
                }
                _ => BuiltinTy::String,
            }),
            PathRoot::Instantiated { class, call } => {
                match self.class_of_target(offset, hir, *class) {
                    // A value naming one of several classes -- a factory's table read by key --
                    // makes an instance of whichever it names, which is each of them. The arm's
                    // value and not a `return`, which skipped every step after the `new`.
                    None => {
                        let classes = self.classes_a_value_names(hir, *class);
                        if classes.len() < 2 {
                            return None;
                        }
                        Self::one_of(classes.into_iter().map(Held::Class).collect())
                    }
                    // What the constructor was given, for a class whose templates its parameters
                    // bind. Only the `new` says what *this* instance holds -- the declaration says
                    // what every instance of the class could.
                    Some(named) => self.instance_of(
                        named,
                        &crate::symbols::CallFacts {
                            offset,
                            hir,
                            literals: call
                                .expr()
                                .and_then(|call| hir.expr(call).literal_arguments())
                                .unwrap_or_default(),
                            call: *call,
                            budget,
                            // A root, so there is no receiver to have been written with arguments.
                            receiver: &[],
                            // The call is an expression here, so its own arguments are read.
                            written: None,
                        },
                    )?,
                }
            }
            // What the guard proved, beside what the declaration already said. Beside, because the
            // two are not alternatives: `assert($mock instanceof Payment)` on a value the signature
            // typed as `MockInterface` leaves something that answers to both, and replacing the
            // interface would take away every method the mock framework put there.
            PathRoot::Narrowed {
                of,
                at,
                class,
                names,
            } => {
                let named = self.class_of_target(offset, hir, *class)?;
                let before = self.resolve_path(*at, hir, of, budget.checked_sub(1)?);
                match (before, names) {
                    (Some(held), false) => self.also_of_class(offset, hir, held, &named),
                    // Nothing said what it was before, so the guard is the whole answer.
                    (None, false) => Held::Class(named),
                    (Some(held), true) => self.instance_or_name(offset, hir, held, named),
                    (None, true) => {
                        Self::one_of(vec![Held::ClassString(named.clone()), Held::Class(named)])
                    }
                }
            }
            // A closure literal. What it gives back is read here rather than at the invocation,
            // because the value travels: `$make = fn (): Query => ...` is a variable holding a
            // factory, and the call that uses it is written somewhere else entirely.
            //
            // Still a callable when the return does not resolve -- `fn (): Unknown => ...` is a
            // callable whose result nothing can name, which is a smaller claim than the nothing
            // this said before and a true one.
            // A list literal, whose element type is the union of what its entries hold. Resolved
            // here rather than at the body layer for the reason a closure is: each entry is itself a
            // path, and following one needs the index.
            //
            // Every entry has to answer, and that is the load-bearing half. A union built from the
            // ones that did would be *narrower than the truth* -- `[1, $unknown]` would read as
            // `int[]` and report the next call that takes a `string[]` -- and a type narrower than
            // the truth is worse than the bare `array` this used to give. So one silent entry gives
            // the bare array back.
            PathRoot::ArrayLiteral(expr) => {
                // The record reading comes first, because the two questions are asked of the same
                // node and only one of them can be true: a literal keyed throughout is a record and
                // a literal keyed nowhere is a list. Asked the other way round a record would fall
                // to the element rule, whose all-or-nothing test its values have no reason to pass.
                let empty = matches!(
                    hir.expr(*expr),
                    phrost_hir::body::ExprData::ArrayLiteral { elements, .. }
                        if hir.expr_list(*elements).is_empty()
                );
                match self.record_literal_fields(hir, *expr, budget) {
                    Some(fields) => Held::Record(fields),
                    // `[]` is the record of no keys -- `array{}` -- which is what lets the writes
                    // that follow fill it the way they fill any other literal.
                    None if empty => Held::Record(Box::default()),
                    None => match self.list_literal_element(hir, *expr, budget) {
                        Some(element) => Held::ListOf(Box::new(element)),
                        None => Held::Builtin(BuiltinTy::Array),
                    },
                }
            }
            PathRoot::Closure(expr) => {
                let at = crate::symbols::CallFacts {
                    offset,
                    hir,
                    literals: &[],
                    call: phrost_body::CallSource::unread(),
                    budget,
                    // A root, so there is no receiver to have been written with arguments.
                    receiver: &[],
                    // The call is an expression here, so its own arguments are read.
                    written: None,
                };
                match self.callback_held(&at, *expr) {
                    Some(returns) => Held::Callable(Box::new(crate::resolve::Callable {
                        returns,
                        literal: Some(*expr),
                    })),
                    None => Held::Builtin(BuiltinTy::Callable),
                }
            }
            // A first-class callable: `strlen(...)`, `$repo->find(...)`. The inner path is the call
            // that was never made, so resolving it gives what invoking this value hands back -- and
            // the wrapper is what keeps the two apart. Without it `$fn = strlen(...)` would hold an
            // `int`, and `$fn('a')` would be a call on one.
            //
            // Still a callable when the callee's return does not resolve, for the reason a closure
            // literal is: "a callable whose result nothing can name" is a smaller claim than
            // nothing at all, and a true one.
            PathRoot::Callable(of) => {
                match self.resolve_path(offset, hir, of, budget.checked_sub(1)?) {
                    Some(returns) => Held::Callable(Box::new(crate::resolve::Callable {
                        returns,
                        // No parameter list to point at: the callee's is declared wherever the
                        // callee is, which is usually not this file.
                        literal: None,
                    })),
                    None => Held::Builtin(BuiltinTy::Callable),
                }
            }
            // A local with steps after it is a value of its own first, and that value is what a
            // call made on it or handed it changed: `$users->transform(...)` makes `$users` a
            // collection of something else, and so changes what `$users->first()` returns. The
            // contract question `held_after_steps` asks at the end is about the *whole* path, which
            // no call before this one was handed -- so without this the bare local and the chain off
            // it answered two different things, and a receiver resolved for goto disagreed with the
            // value the same expression assigned. Through the memo, so it is the answer the bare
            // read at this position already paid for.
            //
            // A local only. `$this` is the root of most paths in a class and almost never what a
            // contract is about: asking for it changed no finding on eight corpora and no answer in
            // Symfony's coverage sweep, while costing every `$this->...` read a second lookup.
            PathRoot::Local(_) if !path.steps.is_empty() => {
                self.resolve_path(offset, hir, &root_alone(path), budget)?
            }
            PathRoot::Local(name) => self.resolve_local_held(offset, name.as_str(), budget)?,
            // What the declaration's value stated, which the index keeps because the value is text
            // in a file a closed buffer does not have.
            PathRoot::Constant(name) => {
                let written = hir.name_ref(*name);
                let declared = self.resolve_name(
                    offset,
                    written.path.as_str(),
                    written.anchor,
                    phrost_hir::ImportKind::Constant,
                )?;
                self.constant_held(offset, hir, declared.fqn.as_str())?
            }
            // An instance of a class is left as it is; every other kind of value PHP turns into a
            // `stdClass` holding it -- an array's keys as properties, a scalar as `scalar`, a null
            // as nothing at all. What could still be either says only `object`.
            PathRoot::ObjectCast(value) => {
                let budget = budget.checked_sub(1)?;
                let cast = self.resolve_path(offset, hir, value, budget);
                let object = Held::Builtin(BuiltinTy::Object);
                match cast {
                    Some(held) => match self.kind_of_held(hir, &held) {
                        // A `?Foo` could be the null that becomes a `stdClass`, so only an object
                        // nothing can take away is kept as itself.
                        Some(BuiltinTy::Object)
                            if self.null_reach_of(hir, &held)
                                == crate::SentinelReach::Impossible =>
                        {
                            held
                        }
                        Some(
                            BuiltinTy::Array
                            | BuiltinTy::Int
                            | BuiltinTy::Float
                            | BuiltinTy::String
                            | BuiltinTy::Bool
                            | BuiltinTy::True
                            | BuiltinTy::False
                            | BuiltinTy::Null,
                        ) => self
                            .class_location("stdClass")
                            .map_or(object, |location| Held::Class(location.fqn)),
                        _ => object,
                    },
                    None => object,
                }
            }
            // An operator PHP settles by what it was given. Both operands have to be known for the
            // answer to be one -- `$count * $rate` where either is a mixed says nothing -- which is
            // why this asks for both and gives up rather than assuming a number.
            PathRoot::Arithmetic {
                operator,
                left,
                right,
            } => {
                let budget = budget.checked_sub(1)?;
                let left = self.resolve_path(offset, hir, left, budget)?;
                let right = self.resolve_path(offset, hir, right, budget)?;
                self.arithmetic_result(offset, hir, *operator, &left, &right)?
            }
            // A string built from pieces holds what the piece holding the most does. A piece that
            // does not resolve adds nothing, which is the same as holding nothing -- the syntax's own
            // reading stands for it.
            PathRoot::Concatenation { holds, pieces } => {
                let budget = budget.checked_sub(1)?;
                let held = pieces.iter().fold(*holds, |held, piece| {
                    match held == BuiltinTy::NonFalsyString {
                        true => held,
                        false => self
                            .resolve_path(offset, hir, piece, budget)
                            .map_or(held, |piece| {
                                held.concatenated(self.piece_held(hir, &piece))
                            }),
                    }
                });
                Held::Builtin(held)
            }
            // A number stepped by one is the same kind of number, and no other scalar steps the way
            // it adds -- so a number is the only scalar answered. Through `scalar_named`, because a
            // builtin arrives in three spellings and only one of them is `Held::Builtin`. The one
            // object that does step that way is of a class overloading the operators: see
            // `stepped_object`.
            // The same budget: a wrapper around a path, not a step along one, so it cannot go
            // round -- and charging for it cut long chains short a level early.
            PathRoot::Generalized(inner) => {
                let held = self.resolve_path(offset, hir, inner, budget)?;
                self.generalized(hir, held)
            }
            PathRoot::Stepped(target) => {
                let budget = budget.checked_sub(1)?;
                let target = self.resolve_path(offset, hir, target, budget)?;
                match self.scalar_named(hir, &target) {
                    Some(number @ (BuiltinTy::Int | BuiltinTy::Float)) => Held::Builtin(number),
                    Some(_) => return None,
                    None => self.stepped_object(offset, hir, &target)?,
                }
            }
            // One value out of several, which is a union -- so only what every operand agrees on
            // can be reached through it. Every one has to resolve: half a union is a claim the code
            // did not make, and offering one operand's members would offer a call that is a fatal
            // error whenever a different branch ran.
            //
            // Each operand at its own position, which is what makes the union the code's rather
            // than one wider than it: `is_array($x) ? $x[1] : $x` selects each side by a condition,
            // and read at the join both sides are the value the condition was written to split.
            PathRoot::EitherOf { operands, unless } => {
                let budget = budget.checked_sub(1)?;
                let mut resolved = Vec::with_capacity(operands.len());
                for operand in operands {
                    if self.null_that_cannot_hold(hir, &operand.value, budget) {
                        continue;
                    }
                    resolved.push(self.resolve_path(operand.at, hir, &operand.value, budget)?);
                }
                self.union_of(offset, hir, resolved, *unless)?
            }
            // What a loop's write from the name's own value may leave: the value before, which is
            // needed, beside each pass that can be read. See `PathRoot::CarriedFromItself`.
            PathRoot::CarriedFromItself { before, at, passes } => {
                let budget = budget.checked_sub(1)?;
                let mut resolved = vec![self.resolve_path(*at, hir, before, budget)?];
                if !self.unrolling_a_pass.replace(true) {
                    resolved.extend(
                        passes.iter().filter_map(|pass| {
                            self.resolve_path(pass.at, hir, &pass.value, budget)
                        }),
                    );
                    self.unrolling_a_pass.set(false);
                }
                self.union_of(offset, hir, resolved, phrost_body::Unless::Nothing)?
            }
            // A name written in a branch the position is not in. The same union, with the one
            // difference `EitherOf` cannot state: each write is read where it was written, and the
            // value before them may not exist at all -- a name written in one branch and nowhere
            // else holds what that branch wrote, and there is no second operand to join it with.
            // A container a loop wrote into through a reference: what it was at the loop's header,
            // widened by what was written -- see `rewritten_elements`.
            PathRoot::RewrittenElements { before, at, writes } => {
                let budget = budget.checked_sub(1)?;
                let held = self.resolve_path(*at, hir, before, budget)?;
                self.rewritten_elements(offset, hir, held, *at, writes.as_deref(), budget)
            }
            PathRoot::MaybeWritten {
                writes,
                read,
                before,
                otherwise,
            } => {
                let budget = budget.checked_sub(1)?;
                let mut resolved = Vec::with_capacity(writes.len() + 1);
                for write in writes {
                    resolved.push(self.resolve_path(write.at, hir, &write.value, budget)?);
                }
                // Last, so that a write is the operand a reduction keeps: what the branch put there
                // is the more specific claim, and the one a reader is asking about. Left out
                // entirely where there is no path that skipped the writes -- see
                // [`Otherwise::Impossible`], which is the claim that the construct's every arm wrote.
                //
                // A read that resolves to nothing is two different things. A name nothing bound
                // before the construct has no value on the skipped path to join, and leaving it out
                // is what it always was. A name that *was* bound to something not known is an
                // operand of unknown type, and leaving that out made the join look surer than the
                // code: `$r = $make(); if ($c) { $r = new A(); }` read as exactly `A`, and every
                // check below took it at its word -- `undefined-method` for `B`'s methods, a
                // certain `null-receiver` where the branch wrote `null`. So it joins as `mixed`:
                // what the other operands say still holds of *some* runs -- a `null` written in one
                // branch is still a possible null -- and nothing is claimed of every run.
                if !matches!(otherwise, phrost_body::Otherwise::Impossible) {
                    match self.resolve_path(*before, hir, read, budget) {
                        Some(held) => {
                            if let Some(held) = self.otherwise(offset, hir, held, otherwise, budget)
                            {
                                resolved.push(held);
                            }
                        }
                        None if self.nothing_bound(hir, *before, read) => {}
                        // Through the skipped path's own guard, as a known value would go: a
                        // `! is_object($term)` the writes sit behind leaves an `object` there.
                        None => {
                            let unknown = Held::Builtin(BuiltinTy::Mixed);
                            if let Some(held) =
                                self.otherwise(offset, hir, unknown, otherwise, budget)
                            {
                                resolved.push(held);
                            }
                        }
                    }
                }
                self.union_of(offset, hir, resolved, phrost_body::Unless::Nothing)?
            }
            // A guard that called a boolean method. The receiver is resolved at the guard, where
            // this narrowing does not reach, and the class comes off that method's own docblock.
            PathRoot::Asserted {
                receiver,
                method,
                when_true,
                at,
            } => {
                let held = self.resolve_path(*at, hir, receiver, budget)?;
                match self
                    .class_of_held(*at, hir, &held)
                    .and_then(|class| self.member_assertion(class.as_str(), method.as_str()))
                {
                    // The asserted class is written in the declaring file, so `self` inside it means
                    // that class rather than the one it was reached through.
                    Some((ty, proves)) if proves == *when_true => Held::Stored { ty, scope: None },
                    // A tag for the other branch: this one proves its negation, where that is a
                    // type -- the rule `asserted_argument_held` reads for the argument form.
                    Some((ty, _)) if self.negation_is_exact(ty) => {
                        match self.skeleton.types().get(ty) {
                            phrost_ty::TypeRef::Named(class) => {
                                let class = class.clone();
                                self.not_of_class(offset, hir, held, class.as_str())
                            }
                            _ => held,
                        }
                    }
                    // No tag, or one whose negation names nothing. The value is what it already
                    // was; a guard that proves nothing must not take away what the declaration said.
                    _ => held,
                }
            }
            // The mirror of `PathRoot::Asserted`: the call is on something else, and the narrowed
            // value is one of its arguments rather than its receiver. `of` is resolved at the
            // guard for the same reason every other guard root here is -- so the callee's own
            // declaration, not `of`'s, is what the tag is read off.
            PathRoot::AssertedArgument {
                of,
                callee,
                argument,
                name,
                when_true,
                at,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                let call = phrost_body::PassedTo {
                    at: *at,
                    callee: (**callee).clone(),
                    passed_as: phrost_body::PassedAs::Argument(*argument),
                    name: name.clone(),
                    class_arguments: Vec::new(),
                    source: phrost_body::CallSource::unread(),
                };
                self.asserted_argument_held(offset, hir, held, &call, *when_true, budget)
            }
            // The member form: the call is on what `of` is reached through, and its tag may speak
            // for `of` itself -- `@phpstan-assert-if-true !null $this->cacheDirectory`.
            PathRoot::AssertedMember { of, at, .. } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.asserted_member_held(offset, hir, held, &path.root, budget)
            }
            // A null guard says what the value is *not*. What it is was settled before the guard,
            // so that is where it is asked -- and a guard does not reach its own position, which is
            // what makes asking there terminate instead of coming back here. The budget goes down
            // as well, because an outer guard found at that earlier position lands here again.
            PathRoot::NotNull { of, at, refused } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.without_sentinels(*at, hir, held, *refused)?
            }
            // An element written into a null or a false made an array of it, and left anything
            // else what it was. See `PathRoot::ElementWrittenInto`.
            PathRoot::ElementWrittenInto { of, at } => {
                let before = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.with_an_element_written(*at, hir, before)
            }
            // The same, for a guard that ruled out `''` and left a null where it was -- and, for a
            // needle the value was found to start with, end with or contain, whatever its text holds.
            PathRoot::NotEmptyString { of, at, like } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.not_an_empty_string(*at, hir, held, *like)
            }
            // The key a container was found to hold is of the kind its keys are -- and only a
            // string key says anything, because PHP stores a numeric string as the integer it
            // spells: `'5'` finds an `array<int, V>`'s key 5, so an int-keyed container leaves a
            // string key a string. An int never finds a string-keyed one's, and neither does a
            // numeric string. A filter over what the key was declared as, never a claim beside it.
            // The classes whose property cannot be of the kind the guard said are not the one the
            // value is. Only a union says anything: one class is what the declaration named, and a
            // guard about its property is about the property.
            //
            // By the property's *native* type, which PHP enforces on every write. A docblock's is a
            // claim, and WordPress's `WP_Post::$post_author` is documented `string` and arrives as
            // an `int` from a REST controller -- which is the very guard that reads it.
            PathRoot::MemberKind {
                of,
                at,
                property,
                kind,
                holds,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.narrowed_union(offset, hir, held, &|operand| {
                    let Some(class) = &operand.class else {
                        return Some(operand.held);
                    };
                    let declared = self
                        .members(class.as_str())
                        .find(phrost_sema::MemberKind::Property, property.as_str())
                        .and_then(|member| member.row.ty)
                        .and_then(|ty| self.kind_of_held(hir, &Held::Stored { ty, scope: None }));
                    let answers = declared.map_or(crate::resolve::Answers::Maybe, |declared| {
                        Self::kind_answers(declared, *kind)
                    });
                    let kept = match answers {
                        crate::resolve::Answers::Maybe => true,
                        crate::resolve::Answers::Yes => *holds,
                        crate::resolve::Answers::No => !*holds,
                    };
                    kept.then_some(operand.held)
                })
            }
            // `isset($m[1])` that held: the sentinels go, as for any path a test reads through, and
            // so does an `array{}` beside an arm that names the key -- the arm
            // `possibly-absent-key` reports a read for.
            PathRoot::HoldsKey { of, at, key } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                let held =
                    self.without_sentinels(*at, hir, held, phrost_body::Refused::TheSentinels)?;
                match self.empty_arm_speaks(*at, hir, &held, key.as_str()) {
                    true => self.narrowed_union(offset, hir, held, &|operand| {
                        (!self.declares_nothing(hir, &operand.held)).then_some(operand.held)
                    }),
                    false => held,
                }
            }
            PathRoot::KeyOf { of, at, container } => {
                let budget = budget.checked_sub(1)?;
                let held = self.resolve_path(*at, hir, of, budget)?;
                // Only a union with something a string key rules out is narrowed at all, so the
                // container -- a resolution of its own, asked under every `isset($map[$key])` --
                // is read only for one. A string key, or a key nothing typed, is answered as is.
                let narrows = self
                    .union_operands(offset, hir, &held)
                    .is_some_and(|operands| {
                        operands.iter().any(|operand| {
                            matches!(
                                operand.kind,
                                Some(
                                    BuiltinTy::Int
                                        | BuiltinTy::Float
                                        | BuiltinTy::Bool
                                        | BuiltinTy::True
                                        | BuiltinTy::False
                                )
                            )
                        })
                    });
                // The arm's value and not a `return`, which would skip the steps after the root.
                let keyed_by_strings = narrows
                    && self
                        .resolve_path(*at, hir, container, budget)
                        .and_then(|container| self.declared_key_kind(hir, &container))
                        == Some(crate::key_kinds::KeyKind::String);
                match keyed_by_strings {
                    true => self.of_kind(offset, hir, held, BuiltinTy::String, true, false),
                    false => held,
                }
            }
            // A needle a strict `in_array` found. Both sides are read before the guard, where it
            // does not reach, and met -- see `found_among`.
            PathRoot::ElementOf { of, at, container } => {
                let budget = budget.checked_sub(1)?;
                let needle = self.resolve_path(*at, hir, of, budget);
                // Every slot at once for a record, which a list literal written out is: the needle
                // is identical to one of its values, and `element_of_held` refuses a record because
                // a keyed read must not be answered from the other keys.
                let element =
                    self.resolve_path(*at, hir, container, budget)
                        .and_then(|container| {
                            self.element_of_held(*at, hir, &container)
                                .or_else(|| self.shape_values(*at, hir, &container))
                        });
                self.found_among(offset, hir, needle, element)?
            }
            // A value an identity found not to be an array literal: read before the guard and
            // compared slot by slot -- see `not_identical_to`.
            PathRoot::NotIdenticalTo { of, at, literal } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.not_identical_to(offset, hir, held, *literal)
            }
            // A tagged union narrowed by what one key was compared with -- see `slot_is`.
            PathRoot::SlotIs {
                of,
                at,
                key,
                literal,
                holds,
                strict,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.slot_is(offset, hir, held, key.as_str(), *literal, *holds, *strict)
            }
            // A loose equality with a string that held -- see `loosely_equal_to`.
            PathRoot::LooselyEqualTo { of, at, literal } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                self.loosely_equal_to(*at, hir, held, *literal)?
            }
            // A strict identity with a constant that held: the subject is none of the sentinels the
            // constant cannot be. A constant nothing here can read leaves the subject as it was,
            // which is the answer for `const NONE = null` too.
            PathRoot::SentinelsRefusedBy {
                of,
                at,
                other,
                other_at,
            } => {
                let budget = budget.checked_sub(1)?;
                let held = self.resolve_path(*at, hir, of, budget)?;
                let refused = self
                    .resolve_path(*other_at, hir, other, budget)
                    .and_then(|other| {
                        match (
                            self.proves_absent(hir, &other, BuiltinTy::Null),
                            self.proves_absent(hir, &other, BuiltinTy::False),
                        ) {
                            (true, true) => Some(phrost_body::Refused::TheSentinels),
                            (true, false) => Some(phrost_body::Refused::NullOnly),
                            (false, _) => None,
                        }
                    });
                match refused {
                    Some(refused) => self.without_sentinels(*at, hir, held, refused)?,
                    None => held,
                }
            }
            PathRoot::NoneOfKinds {
                of,
                at,
                refused,
                kinds,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                let held = self.without_sentinels(*at, hir, held, *refused)?;
                self.none_of_kinds(offset, hir, held, kinds)
            }
            // A call that may have written through a by-reference parameter. `None` when it did
            // not, which leaves the name with no type -- and is why this is reached only where
            // nothing else bound it.
            // Every call that passed the variable, newest first, and the first whose parameter
            // really is by-reference wins. One recorded call was the wrong one of two candidates
            // whenever an ordinary call was written in between -- `fills($found); reads($found);`
            // left `$found` with no type at all, because `reads` was the call recorded and takes
            // its argument by value. The same walk `Self::contract_narrowed` does on its own route,
            // asked here through the same two functions rather than a third copy of the question.
            PathRoot::ByReference { subject, .. } => {
                let budget = budget.checked_sub(1)?;
                let mut written = None;
                // From the asking position and not from the call the root recorded: a statement the
                // offset sits *inside* is not one of its preceding statements, so asking just past
                // the recorded call's own start excludes that call -- and the answer was then empty
                // exactly on the line after the out-parameter, which is where it matters most.
                // The wide walk, because this root exists precisely for a name nothing else
                // bound -- `if (preg_match($p, $s, $m))` writes `$m` and no assignment does. The
                // narrow one is for `contract_narrowed`, which is asked about every vague value and
                // where the same width cost +30 % of `phrost check`.
                // Reversed, because the walk hands them back in source order and the *last* write
                // is the one still standing: `preg_match($p, $s, $m); preg_match_all($q, $s, $m);`
                // leaves `$m` in the second one's shape, and taking the first by-reference call
                // found meant the older tag won every time two of them wrote the same name.
                for call in phrost_body::passed_to_any_call(hir, offset, subject)
                    .into_iter()
                    .rev()
                {
                    let Some(declared) = self.declaration_called(offset, hir, &call, budget) else {
                        continue;
                    };
                    if let Some(found) =
                        self.written_through_reference(offset, hir, &declared, &call, None, budget)
                    {
                        written = Some(found);
                        break;
                    }
                }
                // No call wrote it, so passing it wrote nothing: the name is still one nothing in
                // the file binds, and whoever binds those -- the engine, a template's renderers --
                // answers. A template's `<x-card :post="$post">` passes `$post` and keeps it.
                match (written, &subject.root) {
                    (Some(written), _) => written,
                    (None, PathRoot::Local(name)) if subject.steps.is_empty() => {
                        self.unbound_held(name.as_str(), budget)?
                    }
                    (None, _) => return None,
                }
            }
            // A callback's parameter, from whichever source at the call site says what it
            // receives. Ranked and not joined -- both are claims about one value, so the first
            // that answers is the answer.
            //
            // The declared signature first, because it is a statement rather than a guess: a
            // `@param callable(Application): void` says what the callback is handed, and it is the
            // only thing that can where the sibling is a class name. Then the container, whose
            // element type is right for every function that applies a callback to what it was
            // given beside it -- and which is why the ranking has to happen here rather than where
            // the root is built: the body layer cannot tell whether the callee's declaration will
            // resolve, so building the two as separate roots would always pick the first and take
            // the container reading out of every `array_map` in the project.
            PathRoot::CallbackParameter {
                parameter,
                callee,
                argument,
                argument_name,
                siblings,
                at,
                declared: written,
                source,
            } => {
                let budget = budget.checked_sub(1)?;
                let native = *written;
                let written = written.map(Held::Written);
                let call = phrost_body::PassedTo {
                    at: *at,
                    callee: (**callee).clone(),
                    passed_as: phrost_body::PassedAs::Argument(*argument),
                    name: argument_name.clone(),
                    class_arguments: Vec::new(),
                    source: *source,
                };
                let found = self.declaration_called(offset, hir, &call, budget);
                let declared = found.as_ref().and_then(|found| {
                    self.callback_parameter(found, &call, *parameter)
                        .or_else(|| {
                            self.callback_parameter_bound_by_argument(
                                hir, found, &call, *parameter, budget,
                            )
                        })
                });
                let inferred = match declared {
                    Some(held) => held,
                    // The signature names a template no container holds -- an accumulator -- and
                    // what the container reading would answer is an element, which it is not.
                    None if found.as_ref().is_some_and(|found| {
                        self.callback_parameter_is_unheld_template(found, &call, *parameter)
                    }) =>
                    {
                        return written;
                    }
                    // The containers passed beside the callback, in written order: `array_map`
                    // takes the callback first and `array_filter` second, and nothing here reads a
                    // signature to know which.
                    //
                    // A callback written *first* is handed one element of each container after it,
                    // so its parameters and those containers pair up in order --
                    // `array_map($cb, $timestamps, $payments)`. A callback written after a
                    // container is being told about that one container, and only its first
                    // parameter can be read: a second is a key, an element again or a flag's
                    // business, and telling those apart needs the declaration this branch is the
                    // fallback for.
                    None => {
                        // Only a free function, which is what this pairing describes: `array_map`,
                        // `array_filter`, `usort` and their neighbours take a callback beside the
                        // containers it is handed elements of, and the standard library is where
                        // that shape lives. A *method* taking a callback beside an array is not
                        // that shape at all -- `$validator->sometimes('x', ['Foo', 'Bar'], fn ($i)
                        // => ...)` passes rules, not elements, and reading them as the callback's
                        // parameter gave `$i` a `string` and reported the property access on it.
                        // Whatever the parameter declared, when the container says nothing: a
                        // bare `array` is less than the element and more than no answer at all.
                        let from_a_container = || {
                            if !matches!(**callee, phrost_body::Callee::Function(_)) {
                                return None;
                            }
                            let containers = siblings
                                .iter()
                                .filter_map(|sibling| self.resolve_path(*at, hir, sibling, budget))
                                .filter(|held| self.holds_elements(*at, hir, held))
                                .collect::<Vec<_>>();
                            let container = match argument {
                                0 => containers.get(*parameter)?,
                                _ if *parameter == 0 => containers.first()?,
                                _ => return None,
                            };
                            // A literal resolves as a shape, which has values rather than an
                            // element: `array_map(fn ($s) => ..., [$one, $two])` hands the callback
                            // each of them.
                            self.value_contained(*at, hir, container)
                        };
                        from_a_container().or(written)?
                    }
                };
                // The closure's own declaration is a guarantee: PHP checks it before the body runs,
                // so whatever was inferred may refine it -- `array` into `array<int, Row>` -- and
                // can never contradict it. `Type\converted($from, $into, static fn (array $data):
                // Person => ...)` read `$data` as the element of `$into`, the wrong one of two
                // containers, and every subscript on it was reported as an object used as an array.
                match native {
                    Some(native)
                        if self.fit_held_against_written(*at, hir, &inferred, native)
                            == phrost_ty::compat::Fit::Rejected =>
                    {
                        Held::Written(native)
                    }
                    _ => inferred,
                }
            }
            // A guard named which of the alternatives are left. Resolved before the guard, where
            // the declaration still lists them all, and then filtered to the ones it named.
            //
            // `None` from that resolution is not a reason to give up, which is what `PathRoot::
            // Narrowed` above already gets right: a parameter written `$v` with no hint at all
            // resolves to nothing before the guard, and the guard is then the whole answer rather
            // than no answer. A `?` here meant `if ($v instanceof Baz || $v instanceof Boo)` proved
            // nothing for exactly the parameter that needed it most.
            PathRoot::OneOfClasses { of, at, classes } => {
                let named = classes
                    .iter()
                    .filter_map(|class| self.class_of_target(*at, hir, *class))
                    .collect::<Vec<_>>();
                match self.resolve_path(*at, hir, of, budget.checked_sub(1)?) {
                    Some(held) if named.is_empty() => held,
                    Some(held) => self.of_one_of_classes(offset, hir, held, &named),
                    None if named.is_empty() => return None,
                    None => Self::one_of_classes(&named),
                }
            }
            // An `instanceof` guard ruled a class out. Resolved before the guard, where the
            // declaration still lists every alternative, and then that one is dropped.
            PathRoot::NotOfClass {
                of,
                at,
                class,
                exactly,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                match self.class_of_target(*at, hir, *class) {
                    // Ruling out the class itself rules out everything that is one only where
                    // nothing extends it.
                    Some(named) if *exactly && !self.nothing_extends(named.as_str()) => held,
                    Some(named) => self.not_of_class(offset, hir, held, named.as_str()),
                    // The class the guard named does not resolve, so what it ruled out is unknown
                    // and the value is whatever it already was.
                    None => held,
                }
            }
            // A type predicate said which sort of value it is. What that leaves is decided by what
            // the declaration allowed, so the value is resolved before the guard and its union
            // operands are kept or dropped by kind.
            PathRoot::OfKind {
                of,
                at,
                kind,
                holds,
                settled,
                value,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                let described = self.union_operands(offset, hir, &held).is_some()
                    || self.kind_of_held(hir, &held) != Some(BuiltinTy::Mixed);
                let narrowed = self.of_kind(offset, hir, held, *kind, *holds, *settled);
                // An identity against a value: of the values listed, the one it is. An
                // alternative that is a whole kind stays, since the value is one of its own.
                let narrowed = match value
                    .filter(|_| *holds)
                    .and_then(|value| self.literal_value(hir, value))
                {
                    Some(value) => self.narrowed_union(offset, hir, narrowed, &|operand| {
                        let other = self.literal_of_held(hir, &operand.held);
                        other
                            .is_none_or(|other| value.fits(&other))
                            .then_some(operand.held)
                    }),
                    None => narrowed,
                };
                match described {
                    true => narrowed,
                    false => self.refined_again(hir, of, narrowed),
                }
            }
            // The same guard, with the kind spelled as `gettype()` spells it. A name it never
            // answers proves nothing, and neither does the failed side of `'resource'`: a closed
            // resource is still a resource and reads `'resource (closed)'`.
            PathRoot::OfTypeName {
                of,
                at,
                literal,
                holds,
            } => {
                let held = self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?;
                let kind = match (self.literal_text(hir, *literal), *holds) {
                    (Some("integer"), _) => Some(BuiltinTy::Int),
                    (Some("double"), _) => Some(BuiltinTy::Float),
                    (Some("string"), _) => Some(BuiltinTy::String),
                    (Some("boolean"), _) => Some(BuiltinTy::Bool),
                    (Some("array"), _) => Some(BuiltinTy::Array),
                    (Some("object"), _) => Some(BuiltinTy::Object),
                    (Some("NULL"), _) => Some(BuiltinTy::Null),
                    (Some("resource" | "resource (closed)"), true) => Some(BuiltinTy::Resource),
                    _ => None,
                };
                match kind {
                    Some(kind) => self.of_kind(offset, hir, held, kind, *holds, true),
                    None => held,
                }
            }
            // `=== null` named null outright, so there is nothing to look up: whatever the
            // declaration said, here the value is null and only null.
            PathRoot::Null { strictly: true, .. } => Held::Builtin(phrost_model::BuiltinTy::Null),
            PathRoot::Null {
                of,
                at,
                strictly: false,
            } => self.falsy_part(
                offset,
                hir,
                &self.resolve_path(*at, hir, of, budget.checked_sub(1)?)?,
                reads_no_call(of),
            )?,
            PathRoot::This => self.this_held(offset)?,
            PathRoot::SelfClass => Held::Class(self.enclosing_class(offset)?),
            PathRoot::Parent => Held::Class(self.parent_of_enclosing_class(offset)?),
        };

        let declared = self.held_after_steps(offset, hir, path, budget, held);

        // An assignment *refines* what the slot declares and can never widen it. PHP checks a write
        // against the property's declared type, so at the read the declaration is a guarantee and
        // the write is only worth having where it is the more specific of the two:
        // `$this->node = $storage->load($id)` puts an `?EntityInterface` into a `?NodeInterface`
        // property, and reading the write as the answer took `get()` away from five real call
        // sites. Same rule as a docblock refining a return, and the same reason.
        if let Some(settled) = &settled
            && let Some(at) = settled.written_at
            // Where it was written, not where it was asked for: `$this->next = $this->next->after()`
            // reads its own subject, and reading it here would find this same assignment again.
            && let Some(written) = self.resolve_path(at, hir, &settled.value, budget - 1)
            && declared.as_ref().is_none_or(|declared| {
                self.fit_held_against_held(offset, hir, &written, declared)
                    == phrost_ty::compat::Fit::Accepted
            })
        {
            return Some(written);
        }

        // The write said nothing the declaration does not already allow, so the declaration stands
        // -- and it still takes its null off, because PHP checks a write against the declared type
        // and what got through is both. `$this->rows = JsonUtility::decode($text) ?? [];` into a
        // `?array<int, string>` property is the shape: `decode` is declared `mixed`, which is
        // broader than the declaration and so cannot replace it, while the `??` says the one thing
        // about it that matters here.
        match declared {
            Some(declared)
                if settled.as_ref().is_some_and(|settled| {
                    settled.written_at.is_some()
                        && self.cannot_be_null(offset, hir, &settled.value, budget)
                }) =>
            {
                self.without_null(declared)
            }
            declared => declared,
        }
    }
}

/// Whether a path reaches its value through no call: a local, `$this`, and the properties and
/// elements read off them.
///
/// What a falsy guard on such a value proves is about *that* value. One on a call is read as a slot
/// -- `if ($this->find()) { $this->find()->run(); }` -- which is right for a getter and stretches to
/// a second call the step cannot tell apart, `get(SOME_CONSTANT)` beside `get(OTHER)`. Saying the
/// first was empty is then a claim about the second, so only a value read without a call is the
/// empty array its guard proves.
fn reads_no_call(path: &phrost_body::ValuePath) -> bool {
    let mut path = path;
    while let Some((of, _)) = path.root.narrows() {
        if !path.steps.is_empty() {
            return false;
        }
        path = of;
    }
    matches!(path.root, PathRoot::Local(_) | PathRoot::This)
        && path.steps.iter().all(|step| {
            matches!(
                step,
                phrost_body::PathStep::Property(_) | phrost_body::PathStep::Element(_)
            )
        })
}

/// The path's root with no steps taken off it.
fn root_alone(path: &phrost_body::ValuePath) -> phrost_body::ValuePath {
    phrost_body::ValuePath {
        root: path.root.clone(),
        steps: Vec::new(),
        may_be_absent: false,
    }
}

impl IndexView<'_> {
    /// What `is_subclass_of($x, Foo::class)` leaves of a value it may have read as a class name:
    /// each operand that is a string now names `Foo` or a subclass, each object is a `Foo` as an
    /// `instanceof` would say, and `mixed` may be either. Any other kind -- an `int`, an array --
    /// makes the test false, so it is gone. PHPStan's reading, operand for operand.
    fn instance_or_name(
        &self,
        offset: TextSize,
        hir: &FileHir,
        held: Held,
        named: phrost_model::Name,
    ) -> Held {
        let operands = match self.union_operands(offset, hir, &held) {
            Some(operands) => operands.into_iter().map(|operand| operand.held).collect(),
            None => vec![held.clone()],
        };
        let mut kept = Vec::new();
        let mut objects = Vec::new();
        // An operand that is itself a union -- a stored `string|Foo` beside a null -- has no single
        // kind, so it is taken apart before it is judged, or its string half would be read as an
        // object.
        let mut pending = operands;
        pending.reverse();
        let mut opened = 0_u8;
        while let Some(operand) = pending.pop() {
            let kind = self.kind_of_held(hir, &operand);
            if kind.is_none()
                && opened < 8
                && let Some(inner) = self.union_operands(offset, hir, &operand)
                && inner.len() > 1
            {
                opened += 1;
                pending.extend(inner.into_iter().rev().map(|operand| operand.held));
                continue;
            }
            match kind {
                // A string already naming a subclass keeps the narrower claim.
                Some(BuiltinTy::String) => kept.push(
                    match self.class_named_by_held_class_string(offset, hir, &operand) {
                        Some(below)
                            if below.as_str().eq_ignore_ascii_case(named.as_str())
                                || self.descends_from(
                                    below.as_str(),
                                    named.as_str(),
                                    crate::resolve::HIERARCHY_DEPTH,
                                ) =>
                        {
                            operand
                        }
                        _ => Held::ClassString(named.clone()),
                    },
                ),
                Some(BuiltinTy::Mixed) => {
                    kept.push(Held::ClassString(named.clone()));
                    kept.push(Held::Class(named.clone()));
                }
                // A callable and an iterable may each be an object that passes.
                Some(BuiltinTy::Object | BuiltinTy::Callable | BuiltinTy::Iterable) | None => {
                    objects.push(operand)
                }
                Some(_) => {}
            }
        }
        if !objects.is_empty() {
            kept.push(self.also_of_class(offset, hir, Self::one_of(objects), &named));
        }
        let mut distinct: Vec<Held> = Vec::new();
        for one in kept {
            if !distinct.contains(&one) {
                distinct.push(one);
            }
        }
        match distinct.is_empty() {
            // Nothing the value could be passes the test, so the branch is not reached; what the
            // guard names is still the least surprising answer inside it.
            true => self.also_of_class(offset, hir, held, &named),
            false => Self::one_of(distinct),
        }
    }
}
