//! What every caller of a private method hands it for a parameter declared `array`.
//!
//! `private function totals(array $rows)` says nothing about what is in `$rows`, and a generated
//! `@param array $rows` repeats the signature. A public method's callers are anywhere in the project
//! and the set is never known to be complete; a private one's are all in the class that declares it,
//! which is in the buffer already. So the evidence is whole, and it costs one walk of the file's
//! expressions on a gesture.
//!
//! # Refused rather than guessed
//!
//! The rule `returned_shape` states, from the other side: one call this cannot read settles
//! nothing. And more ways for a call to be unreadable here, because a method can be reached by more
//! than its name -- every one of these gives the parameter back to the bare word:
//!
//! - a call whose receiver does not resolve to the declaring class, or whose name is computed
//!   (`$this->{$name}()`, `[$this, $handler]`): either may be this method, called with anything;
//! - the method named as a callable (`$this->sort(...)`, `[$this, 'sort']`): its arguments are
//!   whatever the code it is handed to passes;
//! - a spread at or before the parameter, which lines up with no single parameter;
//! - an omitted argument whose default is anything but `[]` or `null`;
//! - a method declared in a trait, or a class that uses one: a trait's callers are in every class
//!   that uses it, and a trait's methods run in the class's scope and may call its private ones;
//! - a variadic or by-reference parameter, which no one argument describes.
//!
//! A call inside the method itself that hands the parameter straight back on (`$this->walk($rows)`
//! from `walk`) says nothing either way and is skipped, which is what lets a recursive method be
//! described at all -- but only where the name still is the parameter: not after the body writes
//! it, and not inside a closure, whose own parameter may share the name.

use phrost_hir::{
    FileHir, MemberId,
    body::{ExprData, LiteralKind},
};
use phrost_model::{Name, TextRange};

use crate::{resolve::Held, returned_shape::ArrayWritten, view::FOLLOW_LIMIT, view::IndexView};

/// One parameter of the declaration, as the callers are read against it.
pub(crate) struct Passed<'a> {
    pub(crate) name: Name,
    /// The default as written, which an omitted argument stands for.
    pub(crate) default: Option<&'a str>,
    /// Whether what one caller passed can describe it at all.
    pub(crate) described: bool,
}

/// One call of the method, by what it wrote between its parentheses.
struct Call<'h> {
    args: &'h [phrost_hir::ExprId],
}

impl IndexView<'_> {
    /// For each parameter of the private method `member` declared in the buffer, the shape every
    /// call in its class agrees on -- `None` where nothing settles one.
    ///
    /// `params` are the declaration's names in order, which is how a named argument finds its
    /// position. The answer is positional and as long as `params`.
    pub(crate) fn passed_shapes(
        &self,
        hir: &FileHir,
        member: MemberId,
        owner: &Name,
        params: &[Passed<'_>],
    ) -> Vec<Option<String>> {
        let nothing = || vec![None; params.len()];
        let declared = hir.member(member);
        let class = hir.class(declared.owner);
        if (class.kind != phrost_hir::ClassKind::Class && class.kind != phrost_hir::ClassKind::Enum)
            || !class.uses.is_empty()
        {
            return nothing();
        }
        let Some(calls) =
            self.calls_of_private(hir, class.full_range, owner, declared.name.as_str())
        else {
            return nothing();
        };
        if calls.is_empty() {
            return nothing();
        }
        let own_body = declared.body.map(|body| hir.body(body).range);
        params
            .iter()
            .enumerate()
            .map(
                |(
                    position,
                    Passed {
                        name,
                        default,
                        described,
                    },
                )| {
                    if !described {
                        return None;
                    }
                    let handed_back_on = |range: TextRange| {
                        own_body.is_some_and(|body| {
                            body.contains_range(range)
                                && !Self::written_or_shadowed_in(hir, body, name, range)
                        })
                    };
                    let values = calls.iter().filter_map(|call| {
                        match Self::argument(hir, call, params, position) {
                            Argument::Unreadable => Some(None),
                            Argument::Omitted => Some(match default.map(str::trim) {
                                Some("[]") | Some("array()") => Some(ArrayWritten::Empty),
                                Some(null) if null.eq_ignore_ascii_case("null") => {
                                    Some(ArrayWritten::Null)
                                }
                                _ => None,
                            }),
                            Argument::Written(value) => {
                                // Handed straight back on from inside the method itself.
                                if let ExprData::Variable {
                                    name: passed,
                                    range,
                                } = hir.expr(value)
                                    && passed == name
                                    && handed_back_on(*range)
                                {
                                    return None;
                                }
                                Some(self.array_written_as(hir, value))
                            }
                        }
                    });
                    // A declaration on the input side is a lower bound: what it promises is the kind
                    // of value it takes, and `'cash'` is what one caller happens to pass today.
                    let shape = Self::agreed_shape(
                        values
                            .map(|value| match value {
                                Some(ArrayWritten::Shape(shape)) => {
                                    Some(ArrayWritten::Shape(Self::without_refinements(shape)))
                                }
                                other => other,
                            })
                            .collect::<Vec<_>>(),
                    )?;
                    // A shape that leaves out a key the body reads would make the method's own read
                    // look wrong: the callers' value came from somewhere that said less than the code
                    // relies on, and a tag is no place to repeat that.
                    match own_body {
                        Some(body) if Self::reads_a_key_it_lacks(hir, body, name, &shape) => None,
                        _ => Some(shape),
                    }
                },
            )
            .collect()
    }

    /// Every call of `method` written inside `within`, or `None` when something there may reach it
    /// in a way whose arguments cannot be read -- see the module's list.
    fn calls_of_private<'h>(
        &self,
        hir: &'h FileHir,
        within: TextRange,
        owner: &Name,
        method: &str,
    ) -> Option<Vec<Call<'h>>> {
        let mut calls = Vec::new();
        for (_, expr) in hir.expressions() {
            if !within.contains_range(expr.range()) {
                continue;
            }
            match expr {
                ExprData::MethodCall {
                    receiver,
                    name,
                    args,
                    range,
                    ..
                } => match name {
                    None => return None,
                    Some(name) if name.as_str().eq_ignore_ascii_case(method) => {
                        let path = phrost_body::value_path_of(hir, *receiver)?;
                        match self.resolve_path(range.start(), hir, &path, FOLLOW_LIMIT)? {
                            Held::Class(class)
                                if class.as_str().eq_ignore_ascii_case(owner.as_str()) => {}
                            _ => return None,
                        }
                        calls.push(Call {
                            args: hir.expr_list(*args),
                        });
                    }
                    Some(_) => {}
                },
                ExprData::StaticCall {
                    class,
                    name,
                    args,
                    range,
                    ..
                } => match name {
                    None => return None,
                    Some(name) if name.as_str().eq_ignore_ascii_case(method) => {
                        let named = self.class_of_target(range.start(), hir, *class)?;
                        if !named.as_str().eq_ignore_ascii_case(owner.as_str()) {
                            return None;
                        }
                        calls.push(Call {
                            args: hir.expr_list(*args),
                        });
                    }
                    Some(_) => {}
                },
                ExprData::CallableMember { name, .. } => match name {
                    Some(name) if !name.as_str().eq_ignore_ascii_case(method) => {}
                    _ => return None,
                },
                // `[$this, $handler]`, `[self::class, $handler]`: a callable pair whose name is a
                // value. A first element that names the class some other way -- a string, a
                // constant -- is a list of two things often enough that refusing it would refuse
                // most classes.
                ExprData::ArrayLiteral { elements, .. } => {
                    if let [first, second] = hir.expr_list(*elements)
                        && match hir.expr(*first) {
                            ExprData::Variable { name, .. } => name.as_str() == "this",
                            ExprData::ClassConstAccess { name, .. } => name
                                .as_ref()
                                .is_some_and(|name| name.as_str().eq_ignore_ascii_case("class")),
                            _ => false,
                        }
                        && !matches!(
                            hir.expr(*second),
                            ExprData::Literal {
                                kind: LiteralKind::String,
                                ..
                            }
                        )
                    {
                        return None;
                    }
                }
                _ => {}
            }
        }
        Some(calls)
    }

    /// Whether `$name` at `at` may no longer be the parameter: the body writes it, or `at` is
    /// inside a closure or an arrow function, whose own parameter may share the name.
    fn written_or_shadowed_in(hir: &FileHir, body: TextRange, name: &Name, at: TextRange) -> bool {
        hir.expressions().any(|(_, expr)| {
            body.contains_range(expr.range())
                && match expr {
                    ExprData::Closure { range, .. } => range.contains_range(at),
                    ExprData::Assign { target, .. } => matches!(
                        hir.expr(*target),
                        ExprData::Variable { name: written, .. } if written == name
                    ),
                    _ => false,
                }
        })
    }

    /// Whether the body reads `$name['key']` for a key the top level of `shape` does not name.
    ///
    /// Only a record shape can lack a key; a map or a list says nothing about which keys exist.
    fn reads_a_key_it_lacks(hir: &FileHir, body: TextRange, name: &Name, shape: &str) -> bool {
        let Some(fields) = shape
            .strip_prefix("array{")
            .and_then(|rest| rest.strip_suffix('}'))
        else {
            return false;
        };
        let mut keys: Vec<&str> = Vec::new();
        let (mut depth, mut start) = (0usize, 0usize);
        for (at, character) in fields.char_indices() {
            match character {
                '<' | '{' | '(' | '[' => depth += 1,
                '>' | '}' | ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    keys.push(&fields[start..at]);
                    start = at + 1;
                }
                _ => {}
            }
        }
        keys.push(&fields[start..]);
        let keys: Vec<&str> = keys
            .iter()
            .filter_map(|field| field.split_once(':'))
            .map(|(key, _)| key.trim().trim_end_matches('?').trim_matches(['\'', '"']))
            .collect();
        hir.expressions().any(|(_, expr)| {
            let ExprData::Index {
                base,
                key: Some(key),
                range,
                ..
            } = expr
            else {
                return false;
            };
            body.contains_range(*range)
                && matches!(hir.expr(*base), ExprData::Variable { name: read, .. } if read == name)
                && !keys.contains(&key.as_str())
        })
    }

    /// What one call wrote for the parameter at `position`.
    fn argument(
        hir: &FileHir,
        call: &Call<'_>,
        params: &[Passed<'_>],
        position: usize,
    ) -> Argument {
        let wanted = &params[position].name;
        for (at, &arg) in call.args.iter().enumerate() {
            match hir.expr(arg) {
                ExprData::Argument { spread: true, .. } => return Argument::Unreadable,
                ExprData::Argument {
                    name: Some(name),
                    value,
                    ..
                } => {
                    if name == wanted {
                        return Argument::Written(*value);
                    }
                }
                ExprData::Argument { value, .. } if at == position => {
                    return Argument::Written(*value);
                }
                _ if at == position => return Argument::Written(arg),
                _ => {}
            }
        }
        Argument::Omitted
    }
}

enum Argument {
    Written(phrost_hir::ExprId),
    Omitted,
    Unreadable,
}
