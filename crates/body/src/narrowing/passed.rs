//! Where a value is handed to a call: the callee as the file spells it, by-reference parameters, and
//! the statements that pass a path on, collected once per file.

use super::*;

/// What was called, as the file spells it.
///
/// Two shapes and not one, because the reader looks them up in different tables: a method is found
/// on a class, and a function by the name it was written with.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Callee {
    Member {
        receiver: ValuePath,
        name: phrost_model::Name,
    },
    Function(phrost_hir::NameRefId),
    /// `new Repo($out)` -- the constructor's parameters are the ones to read.
    Constructed(ClassTarget),
}

/// The last call before `offset` that passed `$name` as an argument.
///
/// For a name nothing else binds. `foo($bar)` is how PHP writes an out-parameter, and the variable
/// exists only because the call wrote to it -- so there is no assignment, no parameter and no loop
/// for the usual search to find.
///
/// The last one, because a later call overwrites what an earlier one put there.
pub fn passed_by_reference(hir: &FileHir, offset: TextSize, name: &str) -> Option<ValuePath> {
    let mut found: Option<(TextSize, ValuePath)> = None;

    for scope in Scope::chain_at(hir, offset).iter() {
        // Every call that ran, not only the ones written as a statement of their own. Nobody writes
        // `preg_match($p, $s, $m);` on its own line -- they write `if (preg_match($p, $s, $m))` --
        // and gating on the statement shape meant the name was not bound at all in three of the four
        // ways the function is written. See [`visit_calls_before`].
        crate::walk::visit_calls_before(
            hir,
            hir.body(scope.body()).statements,
            offset,
            &mut |hir, expr, _| {
                let Some((callee, args)) = callee_of(hir, expr) else {
                    return;
                };
                let at = hir.expr(expr).range().start();
                let _ = &callee;
                for &passed in hir.expr_list(args).iter() {
                    let passed = match hir.expr(passed) {
                        ExprData::Argument { value, .. } => *value,
                        _ => passed,
                    };
                    if !Subject::Local(name).is(hir, passed) {
                        continue;
                    }
                    // The newest position, and nothing about *which* call: the reader walks them.
                    let Some(subject) = path_of(hir, passed) else {
                        continue;
                    };
                    if found.as_ref().is_none_or(|(seen, _)| *seen <= at) {
                        found = Some((
                            at,
                            ValuePath::of(PathRoot::ByReference {
                                subject: Box::new(subject),
                                at,
                            }),
                        ));
                    }
                }
            },
        );
    }

    found.map(|(_, path)| path)
}

/// What a call statement calls, and the arguments it was given.
pub fn callee_of(hir: &FileHir, expr: ExprId) -> Option<(Callee, lspkit_arena::IdSlice<ExprId>)> {
    match hir.expr(expr) {
        ExprData::MethodCall {
            receiver,
            name: Some(method),
            args,
            ..
        } => Some((
            Callee::Member {
                receiver: path_of(hir, *receiver)?,
                name: method.clone(),
            },
            *args,
        )),
        ExprData::StaticCall {
            class,
            name: Some(method),
            args,
            ..
        } => Some((
            Callee::Member {
                receiver: ValuePath::of(crate::path::class_path_root(hir, *class)),
                name: method.clone(),
            },
            *args,
        )),
        ExprData::FunctionCall { name, args, .. } => Some((Callee::Function(*name), *args)),
        ExprData::New {
            class, args, range, ..
        } => {
            let _ = range;
            Some((Callee::Constructed(*class), *args))
        }
        _ => None,
    }
}

/// A call written as a statement, which may have done something to what it was passed.
///
/// May, because what it did is written on the *callee* -- `@phpstan-assert !null $param`, a
/// by-reference parameter, or a `@phpstan-self-out` about the value it was called on -- in whatever
/// file that is, and this layer reads one. So it names the call and which part of it the value
/// was, and the reader looks the declaration up.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PassedTo {
    /// Where the call was written. The receiver is resolved there, and so before the call.
    pub at: TextSize,
    pub callee: Callee,
    /// Which part of the call the value was.
    pub passed_as: PassedAs,
    /// The parameter it was written under, for `f(bar: $out)`.
    ///
    /// Which parameter a name fills takes the callee's signature to say, which this layer has none
    /// of -- so the name travels and the reader matches it. `None` for a positional argument.
    pub name: Option<phrost_model::Name>,
    /// The class each argument names, for the arguments written `X::class`.
    ///
    /// Carried because some contracts say only *which* argument names what they prove --
    /// `assertInstanceOf(Foo::class, $actual)` puts the class at the call and the declaration only
    /// says where to look. One entry per argument, so a position lines up with what the tag names.
    pub class_arguments: Vec<Option<ClassTarget>>,
    /// The call itself, for a reader that needs what its other arguments were written with: a
    /// conditional `@param-out` is settled by the flags passed beside the out-parameter.
    /// [`CallSource::unread`] where the reader built this from a root that kept no expression.
    pub source: CallSource,
}

/// Which part of a call a value was handed over as.
///
/// An enum rather than a position with a flag beside it, so a reader that matches an argument to a
/// parameter has to say what it does with a receiver -- read as position zero, `$box->replace($x)`
/// would apply the first parameter's `@param-out` to `$box`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PassedAs {
    /// An argument, counted from zero.
    Argument(usize),
    /// The value the method was called on: `$box->replace($next)` hands `$box` over as surely as
    /// it hands `$next`, and the declaration may say what `$box` holds once it returns. The call
    /// travels with it, because that declaration's arguments are filled from the call's.
    Receiver(CallSource),
}

/// Every call before `offset` that passed `subject` as an argument.
///
/// Every call, and each entry says whether it was a statement of its own -- see
/// [`PassedTo::at_statement`], which is where the two readers of this list part company. Kept
/// separate from the guards, which replace what a value is; an assertion only rules the null out, so
/// the reader applies it to whatever the declaration said rather than instead of it -- and `$x` is
/// still "assigned" in hover afterwards, which it is.
///
/// Asked only about a value that could actually be null, because the walk is not free. See
/// [`IndexView::resolve_path`](../../phrost_view/index.html).
/// Every call that *ran* before `offset` and passed `subject`, whatever position it was written in.
///
/// The wide sibling of [`passed_to_calls`], and the two are separate because they answer different
/// questions and cost different amounts.
///
/// That one is asked about every value whose declaration was vague, which on a real project is most
/// of them, so it stays narrow: only a call written as a statement of its own, which is the shape an
/// `@assert` tag is written on. Widening *it* cost `phrost check` 2.42 s -> 3.15 s on the reference
/// project, +30 %, and the walk is the same walk.
///
/// This one is asked only when nothing else bound the name at all -- the [`PathRoot::ByReference`]
/// reader -- which is rare, and it is where the width is needed. A by-reference parameter writes to
/// the caller's variable wherever the call was written, and eleven shapes of one function are not
/// eleven statements:
///
/// ```php
/// preg_match($p, $s, $m);              // the only one the narrow walk sees
/// if (preg_match($p, $s, $m)) { }      // what everybody writes
/// if (!preg_match($p, $s, $m)) { }
/// if (preg_match($p, $s, $m)) {} else { }
/// $ok = preg_match($p, $s, $m);
/// while (preg_match($p, $s, $m)) { }
/// ```
///
/// # The one unsound shape, kept deliberately
///
/// `if ($flag && preg_match($p, $s, $m)) {} else { $m }` claims a type where the call may not have
/// run. Dropping calls under a short-circuit would also lose
/// `if ($flag && preg_match($p, $s, $m)) { $m }`, which is sound and is written far more often -- so
/// the trade is one wrong answer in the `else` of a short-circuited condition against every right one
/// in the branch it guards. Answering the `else` correctly is a question about which branch a value
/// reached, which is [`crate::reach`]'s and not this walk's.
pub fn passed_to_any_call(hir: &FileHir, offset: TextSize, subject: &ValuePath) -> Vec<PassedTo> {
    let mut checks = Vec::new();
    for scope in Scope::chain_at(hir, offset).iter() {
        crate::walk::visit_calls_before(
            hir,
            hir.body(scope.body()).statements,
            offset,
            // No receiver: what this walk serves is a by-reference parameter, which a receiver
            // never fills.
            &mut |hir, expr, _| {
                collect_passed(hir, expr, subject, &|_| false, &mut checks);
            },
        );
    }
    checks
}

///
/// `among` is the statements [`PassedPaths::statements`] said may pass `subject`, sorted: the walk
/// still decides which of them precede the position, and only they are read. `leaves_receiver` is
/// the name filter the index was built with, and says which calls made *on* `subject` count.
///
/// `speaks` is asked of a statement that precedes the position, before anything else is read off
/// it: whether its callee has anything to say about the value at all. Only of those, and that
/// is the point of asking it here rather than of every statement the index holds -- answering it
/// resolves the callee, which for a method resolves its receiver *where the call was written*, so
/// asked of a statement at or after the position it comes back to this walk for the same value
/// and stops only when the follow budget does.
pub fn passed_to_calls(
    hir: &FileHir,
    offset: TextSize,
    subject: &ValuePath,
    among: &[StmtId],
    leaves_receiver: &dyn Fn(&str) -> bool,
    speaks: &dyn Fn(StmtId) -> bool,
    mutates: &dyn Fn(&FileHir, ExprId) -> bool,
) -> Vec<PassedTo> {
    let mut checks = Vec::new();
    if among.is_empty() {
        return checks;
    }

    for scope in Scope::chain_at(hir, offset).iter() {
        visit_preceding_statements(
            hir,
            hir.body(scope.body()).statements,
            offset,
            // Nothing here can look a callee up, so a catch whose last statement is a call to
            // something declared `never` does not count as leaving. Conservative in the direction
            // that descends less, which is the safe one: the walk then misses an assertion rather
            // than believing one that may not have run.
            &|_, _| false,
            &mut |hir, statement| {
                if among.binary_search(&statement).is_err() || !speaks(statement) {
                    return;
                }
                let Some(call) = statement_call(hir, statement, Some(subject)) else {
                    return;
                };
                let expr = &call;
                // A call lowering knows fills the value is a binding of it, read where the name is
                // bound (`Scope::written_back_before`) -- so it is already in what the reader holds,
                // and a guard since may have narrowed it. Read again here it would put back what
                // `if (!$m) { return; }` took out.
                if fills(hir, *expr, subject) {
                    return;
                }
                // A write past the call makes what the call said about the value stale, which is
                // the rule a guard already answers to in `narrowing_at` -- and a call statement is
                // read here as exactly that, a guard. `sort($term); $term = implode(',', $term);`
                // left the by-reference `array` standing over the string written after it, and
                // every check downstream read the name as the array it no longer was.
                // From the call rather than the statement: an `if` whose condition was the call
                // ends past its branches, and a write in one of them is after the call too.
                let ends = hir.expr(call).range().end();
                if scope.may_be_assigned_between(
                    hir,
                    Subject::Expression(subject),
                    ends,
                    offset,
                    &|_, _| false,
                ) || Scope::called_on_between(hir, scope.body(), subject, ends, offset, mutates)
                {
                    return;
                }
                collect_passed(hir, *expr, subject, leaves_receiver, &mut checks);
            },
        );
    }

    checks
}

/// What one statement's call was handed `subject` as: the entries [`passed_to_calls`] collects from
/// it, without asking whether it precedes anything.
///
/// For a reader that settles something about a statement once -- whether its callee says anything
/// about the value at all -- rather than once per position that reads the value.
pub fn passed_by_statement(
    hir: &FileHir,
    statement: StmtId,
    subject: &ValuePath,
    leaves_receiver: &dyn Fn(&str) -> bool,
) -> Vec<PassedTo> {
    let mut checks = Vec::new();
    if let Some(call) = statement_call(hir, statement, Some(subject)) {
        collect_passed(hir, call, subject, leaves_receiver, &mut checks);
    }
    checks
}

/// The call a statement makes, for a reader of what calls hand a value over: the statement itself
/// when it is a call, and the value of an assignment when that is one -- `$process =
/// proc_open($command, $spec, $pipes);` fills `$pipes` exactly as the bare call would, and reading
/// only the bare call left `$pipes = [];` above it as what the name held after.
///
/// And the condition of an `if`, when it is the call or its negation: `if (!$rules->apply($log,
/// $reasons)) { return; }` ran the call on every path past it, whichever branch was taken. Nothing
/// deeper in a condition -- the right of an `&&` may not have run, and the walk serves an
/// `@assert` too, which a call under an `||` does not establish.
///
/// With `subject`, not an assignment to it: `$x = f($x)` writes the call's result over whatever
/// the call left in `$x`, so the call has nothing lasting to say about it.
fn statement_call(hir: &FileHir, statement: StmtId, subject: Option<&ValuePath>) -> Option<ExprId> {
    let expr = match hir.stmt(statement) {
        StmtData::Expr { expr, .. } => expr,
        StmtData::If { condition, .. } => {
            let call = match hir.expr(*condition) {
                ExprData::Not { value, .. } => *value,
                _ => *condition,
            };
            return crate::walk::is_call(hir, call).then_some(call);
        }
        _ => return None,
    };
    let ExprData::Assign { target, value, .. } = hir.expr(*expr) else {
        return Some(*expr);
    };
    let calls = crate::walk::is_call(hir, *value);
    let overwritten = subject.is_some_and(|subject| {
        path_of(hir, *target).is_some_and(|target| crate::path::same_slot(&target, subject))
    });
    (calls && !overwritten).then_some(*value)
}

/// Which statement calls hand each path over, for the whole file -- the index behind
/// [`passed_to_calls`].
///
/// That walk is asked per position: every time a value is resolved, the statements before it are
/// visited for a call the value was passed to, and each call visited had its receiver and arguments
/// read. A receiver written two hundred times in one function -- `$scripts->add(...)` in
/// WordPress's `script-loader.php` -- paid for that two hundred times over, and the file took seven
/// seconds to check. Which statements pass which path is a property of the tree, settled once; the
/// walk keeps deciding which of them *precede* the position, and reads only those.
///
/// A superset by construction: every call shape the walk reads is read here, in every scope, and
/// each path is kept without its nullsafe flag, which is the one field
/// [`same_slot`](crate::path::same_slot) does not compare. The one thing left out is a value with
/// no name -- a literal, a cast -- which no call can have said anything lasting about; see
/// [`ValuePath::names_a_value`].
///
/// A method call's receiver is recorded only where `leaves_receiver` says its name may be declared
/// to change what the receiver holds. Every receiver of every call is most of the file, and a path
/// with statements recorded is one the walk then runs for -- so the name filter is what keeps a
/// value that is only ever called on out of the walk entirely.
#[derive(Debug, Default)]
pub struct PassedPaths(std::collections::HashMap<ValuePath, Vec<StmtId>>);

impl PassedPaths {
    pub fn of(hir: &FileHir, leaves_receiver: &dyn Fn(&str) -> bool) -> Self {
        let mut passed: std::collections::HashMap<ValuePath, Vec<StmtId>> =
            std::collections::HashMap::new();
        for scope in Scope::every_scope(hir) {
            crate::walk::visit_every_statement(
                hir,
                hir.body(scope.body()).statements,
                &mut |hir, statement| {
                    let Some(call) = statement_call(hir, statement, None) else {
                        return;
                    };
                    let expr = &call;
                    if let Some(mut path) = receiver_left_changed(hir, *expr, leaves_receiver) {
                        path.may_be_absent = false;
                        let statements = passed.entry(path).or_default();
                        if statements.last() != Some(&statement) {
                            statements.push(statement);
                        }
                    }
                    let args = match hir.expr(*expr) {
                        ExprData::MethodCall { args, .. }
                        | ExprData::StaticCall { args, .. }
                        | ExprData::FunctionCall { args, .. }
                        | ExprData::New { args, .. } => args,
                        _ => return,
                    };
                    for &argument in hir.expr_list(*args) {
                        let value = match hir.expr(argument) {
                            ExprData::Argument { value, .. } => *value,
                            _ => argument,
                        };
                        // The target of an assignment passed in place, as `collect_passed` reads it.
                        let value = match hir.expr(value) {
                            ExprData::Assign { target, .. } => *target,
                            _ => value,
                        };
                        // Only a value with a name. A literal's path is the type it produces, so
                        // every `1` in the file would be recorded as one value handed to every
                        // call that took any of them -- and each read of one would then walk them
                        // all. See `ValuePath::names_a_value`.
                        if let Some(mut path) = path_of(hir, value).filter(ValuePath::names_a_value)
                        {
                            path.may_be_absent = false;
                            let statements = passed.entry(path).or_default();
                            if statements.last() != Some(&statement) {
                                statements.push(statement);
                            }
                        }
                    }
                },
            );
        }
        for statements in passed.values_mut() {
            statements.sort_unstable();
            statements.dedup();
        }
        Self(passed)
    }

    /// The statements whose call may pass `path`; empty for a path no call is handed.
    pub fn statements(&self, path: &ValuePath) -> &[StmtId] {
        let mut key = path.clone();
        key.may_be_absent = false;
        self.0.get(&key).map_or(&[], Vec::as_slice)
    }
}

/// The receiver of a method call whose name `leaves_receiver` admits, when it is a value that
/// keeps what a call leaves in it.
///
/// A local, `$this`, or a property of one of them. A receiver reached through a call is not one:
/// `$repo->items()->transform(...)` changed whatever `items()` handed back that time, and the next
/// `$repo->items()` may be another object altogether -- so reading it as the same slot would carry
/// one call's answer onto a different value.
fn receiver_left_changed(
    hir: &FileHir,
    expr: ExprId,
    leaves_receiver: &dyn Fn(&str) -> bool,
) -> Option<ValuePath> {
    let ExprData::MethodCall {
        receiver,
        name: Some(method),
        ..
    } = hir.expr(expr)
    else {
        return None;
    };
    if !leaves_receiver(method.as_str()) {
        return None;
    }
    let path = path_of(hir, *receiver)?;
    let keeps = path
        .steps
        .iter()
        .all(|step| matches!(step, crate::path::PathStep::Property(_)))
        && match path.root {
            PathRoot::Local(_) | PathRoot::This => true,
            // A static property: `Registry::$items->transform(...)`.
            PathRoot::Class(_) => !path.steps.is_empty(),
            _ => false,
        };
    keeps.then_some(path)
}

/// The entries one call contributes, shared by the narrow walk and the wide one.
///
/// One copy, because two would be the shape this file already warns about: the walks differ in
/// *which* calls they reach and in nothing else.
fn collect_passed(
    hir: &FileHir,
    expr: ExprId,
    subject: &ValuePath,
    leaves_receiver: &dyn Fn(&str) -> bool,
    checks: &mut Vec<PassedTo>,
) {
    let expr = &expr;
    let (callee, args) = match hir.expr(*expr) {
        ExprData::MethodCall {
            receiver,
            name: Some(method),
            args,
            ..
        } => match path_of(hir, *receiver) {
            Some(receiver) => (
                Callee::Member {
                    receiver,
                    name: method.clone(),
                },
                args,
            ),
            None => return,
        },
        ExprData::StaticCall {
            class,
            name: Some(method),
            args,
            ..
        } => (
            Callee::Member {
                receiver: ValuePath::of(crate::path::class_path_root(hir, *class)),
                name: method.clone(),
            },
            args,
        ),
        // A free function, which is where both a by-reference parameter and a project's
        // own `assertFoo()` helper are most often written.
        ExprData::FunctionCall { name, args, .. } => (Callee::Function(*name), args),
        // `new Foo($out)` -- a constructor takes a by-reference parameter exactly as a method
        // does, and `passed_by_reference` already binds the name off one. Without this arm the
        // binding existed and the reader, walking the calls that passed the value, found none.
        ExprData::New { class, args, .. } => (Callee::Constructed(*class), args),
        _ => return,
    };

    let class_arguments = hir
        .expr_list(*args)
        .iter()
        .map(|&passed| class_constant_of(hir, passed))
        .collect::<Vec<_>>();

    // The receiver first, because PHP evaluates it first.
    if let Some(receiver) = receiver_left_changed(hir, *expr, leaves_receiver)
        && same_slot(&receiver, subject)
    {
        checks.push(PassedTo {
            at: hir.expr(*expr).range().start(),
            callee: callee.clone(),
            passed_as: PassedAs::Receiver(CallSource::of(*expr)),
            name: None,
            class_arguments: class_arguments.clone(),
            source: CallSource::of(*expr),
        });
    }

    for (argument, &passed) in hir.expr_list(*args).iter().enumerate() {
        // A named argument wraps what was passed; the value inside is what the check is
        // about, and the name is which parameter it filled.
        let (name, passed) = match hir.expr(passed) {
            ExprData::Argument { name, value, .. } => (name.clone(), *value),
            _ => (None, passed),
        };
        // An assignment passed in place hands over the value it wrote, and writes it first: the
        // call is about the target from its end on, which is after the write it holds.
        // `assertInstanceOf(Pivot::class, $fresh = $pivot->fresh())` is the shape.
        let assigned = matches!(hir.expr(passed), ExprData::Assign { .. });
        if Subject::Expression(subject).wrote(hir, passed) {
            let range = hir.expr(*expr).range();
            checks.push(PassedTo {
                at: match assigned {
                    true => range.end(),
                    false => range.start(),
                },
                callee: callee.clone(),
                passed_as: PassedAs::Argument(argument),
                name: name.clone(),
                class_arguments: class_arguments.clone(),
                source: CallSource::of(*expr),
            });
        }
    }
}
