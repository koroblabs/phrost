//! A value used in a way no value of its kind can be.
//!
//! Two of PHP's `Error`s, both certain once the value's kind is known: `Value of type int is not
//! callable` and `clone(): Argument #1 ($object) must be of type object`. Each stops the line, so
//! like [`non_object_receiver`](crate::MemberAccessOutcome) this is proof rather than an absence of
//! knowledge.
//!
//! # Which kinds, which was run and not reasoned
//!
//! Asked of PHP 8.5.10, and two of the answers are why this cannot be "not an object":
//!
//! * a **string** is callable -- `$f = 'strlen'; $f('ab')` is how PHP has always written a callback;
//! * an **array** is callable too -- `[$object, 'method']` is the other spelling.
//!
//! So only `int`, `float`, `bool` and `null` are certainly not callable. `clone` is stricter and
//! takes an object alone, so every scalar, `array` and `null` is refused there.
//!
//! # An object of a class nothing can extend
//!
//! Three more `Error`s, and each is about what a class declares rather than what kind a value is:
//! `Object of type Foo is not callable` (no `__invoke`), `Cannot use object of type Foo as array`
//! (no `ArrayAccess` -- for a read, a write, an append, `isset` and `??` alike, all run against
//! 8.5.10), and `Object of class Foo could not be converted to string` (no `__toString`, wherever
//! `phrost_body::converted_to_string` says PHP converts). A class lacking one today is one a subclass may still
//! supply, so only a `final` class or an enum written in PHP is settled -- see
//! `resolve::object_kinds`, whose answer the compatibility judgement shares.
//!
//! A third shape joins them for the same reason: `$x::CONST`, `$x::method()` and `new $x` each need
//! a class, and PHP takes either an object *or the class's name as a string* -- `Class name must be
//! a valid object or a string` is the error, and it names the two that work.
//!
//! # Arithmetic
//!
//! `Unsupported operand types`, run against 8.6.1 for `+`, `-`, `*`, `/`, `**`, their compound
//! assignments, a sign (`-$x` is `$x * -1`) and `++`/`--`: an array is refused everywhere but beside
//! another array under `+`, and an object always, unless its class is one of the three internal ones
//! that overload the operators. Not `%`, the bitwise operators or the shifts, which refuse an array
//! just the same: lowering folds them into one int-producing node with `<=>`, which takes two arrays
//! happily, and a rule that cannot tell them apart would be guessing.
//!
//! # A write, an unpacking and a throw
//!
//! Three more, run against 8.6.1. An element written into an `int`, a `float` or `true` is `Cannot
//! use a scalar value as an array` -- `null` and `false` become arrays instead -- and into a string
//! only `[]` and a key no integer reads are refused. `...$x` takes an array or a `Traversable`, so
//! every scalar is refused and a final class that is no `Traversable`. And `throw` takes an object
//! whose class is a `Throwable`, which for a *class* is settled whatever its finality: nothing
//! written in PHP implements `Throwable` except by extending `Exception` or `Error`, and a class has
//! one parent -- see `resolve::object_kinds::class_is_throwable`.
//!
//! And a computed member name, which is two rules and not one. A property's name is *converted*, so
//! `$x->{$name}` fails only where `$name` is an object with no string form -- the `__toString` rule
//! again. A method's name must *be* a string: `$x->{$name}()` raises `Method name must be a string`
//! for an `int`, and for a `Stringable` object too.

use phrost_hir::{FileHir, body::ExprData};
use phrost_model::{BuiltinTy, TextRange};

use crate::view::{FOLLOW_LIMIT, IndexView};

/// One value used in a way its kind does not allow.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ImpossibleUse {
    /// The value itself, which is what a report underlines.
    pub range: TextRange,
    pub kind: BuiltinTy,
    pub used: UsedAs,
    /// The class, when the value is an object refused for what its class does not declare. `kind`
    /// is `object` then.
    pub class: Option<phrost_model::Name>,
}

/// What was done with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UsedAs {
    /// `$x()`, which needs a callable.
    Invoked,
    /// `clone $x`, which needs an object.
    Cloned,
    /// `$x::CONST`, `$x::method()`, `new $x` -- each needs a class, which a value gives by being an
    /// object or by being the class's *name*.
    AsAClassName,
    /// `$x[...]`, which on an object needs an `ArrayAccess`. Scalars are `non-array-subscript`'s.
    Subscripted,
    /// Converted to a string -- an operand of `.`, a hole in an interpolated string, `.=`, a
    /// `(string)` cast, `echo` -- or a computed property name, each of which on an object needs a
    /// `__toString`. Only objects: a scalar converts, and an array is a
    /// warning rather than an error.
    AsAString,
    /// A computed method name, `$x->{$name}()`, which has to be a string and is converted from
    /// nothing -- not even from an object that declares `__toString`.
    AsAMethodName,
    /// An operand of `+`, `-`, `*`, `/`, `**`, of their compound assignments, of a sign, or of
    /// `++`/`--` -- where an array is refused beside anything but another array under `+`, and
    /// everywhere else, and an object is refused unless its class overloads the operators.
    InArithmetic,
    /// `$x['k'] = ...` and every compound form of it: `Cannot use a scalar value as an array` for an
    /// `int`, a `float` and `true`, and for a string a key PHP cannot read as a position --
    /// `Cannot access offset of type string on string`. Not `false` (a deprecation, and an array
    /// after it) nor `null`, which becomes one.
    ElementWritten,
    /// `$x[] = ...`, which a string refuses too: `[] operator not supported for strings`.
    AppendedTo,
    /// `f(...$x)` and `[...$x]`: `Only arrays and Traversables can be unpacked`.
    Spread,
    /// `throw $x`: `Can only throw objects`, and for an object `Cannot throw objects that do not
    /// implement Throwable`.
    Thrown,
}

/// The classes whose objects PHP lets into arithmetic: the three that overload the operators, and
/// the one interface among them that something else could be declared as. Every other object is
/// `Unsupported operand types` -- a class written in PHP cannot overload an operator, and the three
/// are final, so nothing below them can either.
const OVERLOADS_OPERATORS: &[&str] = &["GMP", "BcMath\\Number", "FFI\\CData", "Stringable"];

impl IndexView<'_> {
    /// Every invocation and `clone` in the current file whose value cannot take it.
    pub fn impossible_uses(&self) -> Vec<ImpossibleUse> {
        let Some(open) = self.current() else {
            return Vec::new();
        };
        let hir = open.hir();
        let mut out = Vec::new();

        phrost_body::visit_every_expression(hir, &mut |hir, expr| {
            // Beside whatever else the expression asks of a value: `$class::{$name}()` needs a
            // class of the one and a string of the other.
            if let ExprData::MethodCall {
                selector: Some(selector),
                ..
            }
            | ExprData::StaticCall {
                selector: Some(selector),
                ..
            }
            | ExprData::CallableMember {
                selector: Some(selector),
                ..
            } = hir.expr(expr)
            {
                self.refused(hir, *selector, UsedAs::AsAMethodName, &mut out);
            }
            let (subject, used) = match hir.expr(expr) {
                ExprData::IndirectCall { callee, .. } => (*callee, UsedAs::Invoked),
                ExprData::Argument {
                    spread: true,
                    value,
                    ..
                }
                | ExprData::ArrayElement {
                    kind: phrost_hir::body::ArrayElementKind::Spread,
                    value,
                    ..
                } => (*value, UsedAs::Spread),
                ExprData::Throw { value, .. } => (*value, UsedAs::Thrown),
                ExprData::Cloned { value, .. } => (*value, UsedAs::Cloned),
                ExprData::StaticCall { class, .. }
                | ExprData::StaticPropertyAccess { class, .. }
                | ExprData::ClassConstAccess { class, .. }
                | ExprData::New { class, .. } => match class {
                    phrost_hir::body::ClassTarget::Expr(id) => (*id, UsedAs::AsAClassName),
                    _ => return,
                },
                ExprData::Arithmetic {
                    operator,
                    left,
                    right,
                    ..
                } => {
                    self.refused_in_arithmetic(hir, *operator, *left, *right, &mut out);
                    self.refused_in_arithmetic(hir, *operator, *right, *left, &mut out);
                    return;
                }
                ExprData::Signed { value, .. } => {
                    self.refused_operand(hir, *value, None, &mut out);
                    return;
                }
                // `$x += 1`, read before it is written, and `$x++`, which is the one compound
                // assignment with nothing on the right.
                ExprData::CompoundAssign {
                    target,
                    value,
                    arithmetic,
                    ..
                } => {
                    self.refused_element_write(hir, *target, &mut out);
                    match (value, arithmetic) {
                        (Some(value), Some(operator)) => {
                            self.refused_in_arithmetic(hir, *operator, *target, *value, &mut out);
                            self.refused_in_arithmetic(hir, *operator, *value, *target, &mut out);
                        }
                        (None, _) => self.refused_operand(hir, *target, None, &mut out),
                        _ => {}
                    }
                    return;
                }
                ExprData::Index { base, .. } => {
                    self.refused_object(hir, *base, UsedAs::Subscripted, &mut out);
                    return;
                }
                ExprData::Assign { target, .. } => {
                    self.refused_element_write(hir, *target, &mut out);
                    return;
                }
                ExprData::PropertyAccess {
                    selector: Some(selector),
                    ..
                } => {
                    self.refused_object(hir, *selector, UsedAs::AsAString, &mut out);
                    return;
                }
                _ => return,
            };
            self.refused(hir, subject, used, &mut out);
        });

        // Every place PHP converts a value to a string -- see `phrost_body::converted_to_string`.
        for converted in phrost_body::converted_to_string(hir) {
            self.refused_object(hir, converted, UsedAs::AsAString, &mut out);
        }

        out.sort_by_key(|one| one.range.start());
        out
    }

    /// A value its kind refuses for `used`, or -- for the uses an object can fail by being one --
    /// whose class does.
    fn refused(
        &self,
        hir: &FileHir,
        subject: phrost_hir::ExprId,
        used: UsedAs,
        out: &mut Vec<ImpossibleUse>,
    ) {
        if matches!(
            used,
            UsedAs::Invoked | UsedAs::AsAMethodName | UsedAs::Spread | UsedAs::Thrown
        ) {
            self.refused_object(hir, subject, used, out);
        }
        let Some(kind) = self.kind_of(hir, subject) else {
            return;
        };
        if refuses(used, kind) {
            out.push(ImpossibleUse {
                range: hir.expr(subject).range(),
                kind,
                used,
                class: None,
            });
        }
    }

    /// A local holding an object of one class, refused for what that class cannot declare.
    ///
    /// A plain local only, for the reason [`Self::kind_of`] gives, and a value that cannot be null:
    /// a `?Foo` invoked is the null check's first, and one finding per mistake.
    fn refused_object(
        &self,
        hir: &FileHir,
        subject: phrost_hir::ExprId,
        used: UsedAs,
        out: &mut Vec<ImpossibleUse>,
    ) {
        if !matches!(hir.expr(subject), ExprData::Variable { .. }) {
            return;
        }
        let at = hir.expr(subject).range().start();
        let Some(path) = phrost_body::value_path_of(hir, subject) else {
            return;
        };
        let Some(held) = self.resolve_path(at, hir, &path, FOLLOW_LIMIT) else {
            return;
        };
        if self.null_reach_of(hir, &held) != crate::references::SentinelReach::Impossible {
            return;
        }
        let Some(class) = self.class_of_held(at, hir, &held) else {
            return;
        };
        let answers = match used {
            UsedAs::Invoked => self.class_answers_kind(class.as_str(), BuiltinTy::Callable),
            UsedAs::AsAString => self.class_answers_kind(class.as_str(), BuiltinTy::String),
            UsedAs::Subscripted => self.class_takes_a_subscript(class.as_str()),
            // No object names a method, whatever it declares.
            UsedAs::AsAMethodName => crate::resolve::Answers::No,
            UsedAs::Spread => self.class_answers_kind(class.as_str(), BuiltinTy::Iterable),
            UsedAs::Thrown => self.class_is_throwable(class.as_str()),
            UsedAs::Cloned
            | UsedAs::AsAClassName
            | UsedAs::InArithmetic
            | UsedAs::ElementWritten
            | UsedAs::AppendedTo => return,
        };
        if answers == crate::resolve::Answers::No {
            out.push(ImpossibleUse {
                range: hir.expr(subject).range(),
                kind: BuiltinTy::Object,
                used,
                class: Some(class),
            });
        }
    }

    /// An element written into a local that is a scalar -- see [`UsedAs::ElementWritten`], run
    /// against 8.6.1. One level only: `$n['a']['b'] = 1` fails on `$n` the same way, and is the
    /// outer `Index`'s base rather than this one's.
    fn refused_element_write(
        &self,
        hir: &FileHir,
        target: phrost_hir::ExprId,
        out: &mut Vec<ImpossibleUse>,
    ) {
        let ExprData::Index {
            base, index, key, ..
        } = hir.expr(target)
        else {
            return;
        };
        let Some(kind) = self.kind_of(hir, *base) else {
            return;
        };
        let used = match index {
            None => UsedAs::AppendedTo,
            Some(_) => UsedAs::ElementWritten,
        };
        // A string takes a write at a position -- `$s[0] = 'x'` runs -- so only a key no integer
        // reads is the error, and only a literal one says so.
        let refused = match (kind, used) {
            (BuiltinTy::String, UsedAs::ElementWritten) => key
                .as_ref()
                .is_some_and(|key| key.as_str().parse::<i64>().is_err()),
            _ => refuses(used, kind),
        };
        if refused {
            out.push(ImpossibleUse {
                range: hir.expr(*base).range(),
                kind,
                used,
                class: None,
            });
        }
    }

    /// One operand of a binary arithmetic operator, beside the other.
    fn refused_in_arithmetic(
        &self,
        hir: &FileHir,
        operator: phrost_hir::body::ArithmeticOp,
        operand: phrost_hir::ExprId,
        other: phrost_hir::ExprId,
        out: &mut Vec<ImpossibleUse>,
    ) {
        let beside = (operator == phrost_hir::body::ArithmeticOp::Add).then_some(other);
        self.refused_operand(hir, operand, beside, out);
    }

    /// An array or an object where PHP throws `Unsupported operand types` -- run against 8.6.1 for
    /// every operator here, `++`/`--` (`Cannot increment array`) and a sign included.
    ///
    /// `beside` is the other operand of a `+`, which joins two arrays: there an array is refused
    /// only beside a value that is certainly no array, and no object either -- that one is refused
    /// on its own, and one mistake is one finding. A plain local only, for the reason
    /// [`Self::kind_of`] gives, and one that cannot be null: `null + 1` is `1`, and a value that may
    /// be either is not certain.
    fn refused_operand(
        &self,
        hir: &FileHir,
        operand: phrost_hir::ExprId,
        beside: Option<phrost_hir::ExprId>,
        out: &mut Vec<ImpossibleUse>,
    ) {
        if !matches!(hir.expr(operand), ExprData::Variable { .. }) {
            return;
        }
        let at = hir.expr(operand).range().start();
        let Some(path) = phrost_body::value_path_of(hir, operand) else {
            return;
        };
        let Some(held) = self.resolve_path(at, hir, &path, FOLLOW_LIMIT) else {
            return;
        };
        if self.null_reach_of(hir, &held) != crate::references::SentinelReach::Impossible {
            return;
        }
        let class = match self.kind_of_held(hir, &held) {
            Some(BuiltinTy::Array) => {
                if let Some(other) = beside
                    && !self.certainly_a_scalar(hir, other)
                {
                    return;
                }
                None
            }
            Some(BuiltinTy::Object) => {
                let Some(class) = self.class_of_held(at, hir, &held) else {
                    return;
                };
                let name = class.as_str().trim_start_matches('\\');
                if OVERLOADS_OPERATORS
                    .iter()
                    .any(|overloads| overloads.eq_ignore_ascii_case(name))
                {
                    return;
                }
                Some(class)
            }
            _ => return,
        };
        out.push(ImpossibleUse {
            range: hir.expr(operand).range(),
            kind: match class {
                Some(_) => BuiltinTy::Object,
                None => BuiltinTy::Array,
            },
            used: UsedAs::InArithmetic,
            class,
        });
    }

    /// Whether a value is certainly a scalar or a null -- what an array beside it under `+` cannot
    /// join. Any expression, since a literal is the commonest thing written there.
    fn certainly_a_scalar(&self, hir: &FileHir, expr: phrost_hir::ExprId) -> bool {
        let Some(path) = phrost_body::value_path_of(hir, expr) else {
            return false;
        };
        let at = hir.expr(expr).range().start();
        let Some(held) = self.resolve_path(at, hir, &path, FOLLOW_LIMIT) else {
            return false;
        };
        matches!(
            self.kind_of_held(hir, &held),
            Some(
                BuiltinTy::Int
                    | BuiltinTy::Float
                    | BuiltinTy::String
                    | BuiltinTy::Bool
                    | BuiltinTy::True
                    | BuiltinTy::False
            )
        ) && self.null_reach_of(hir, &held) == crate::references::SentinelReach::Impossible
            || matches!(self.kind_of_held(hir, &held), Some(BuiltinTy::Null))
    }

    /// The builtin kind an expression certainly holds, if it certainly holds one.
    ///
    /// Only a plain local variable, which is the same line `SubscriptSite::base_is_local` draws and
    /// for the same reason: a kind read off an **untyped property** is a starting value rather than
    /// a claim. Drupal core writes `new $this->containerClass(...)` beside `$this->machineFormat =
    /// TRUE;` and a table missing the parent class answers `bool` for the first -- eight reports,
    /// none of them real. A parameter and a local are what the declaration actually states.
    fn kind_of(&self, hir: &FileHir, expr: phrost_hir::ExprId) -> Option<BuiltinTy> {
        if !matches!(hir.expr(expr), ExprData::Variable { .. }) {
            return None;
        }
        let path = phrost_body::value_path_of(hir, expr)?;
        let held = self.resolve_path(hir.expr(expr).range().start(), hir, &path, FOLLOW_LIMIT)?;
        self.scalar_named(hir, &held)
    }
}

/// Whether a value of this kind certainly cannot be used this way.
///
/// Each list names its kinds rather than negating a short one, for the reason `holds_no_elements`
/// gives about the same vocabulary: `BuiltinTy` is closed by convention and not by the type system,
/// so a variant added later must not fall into a *refused* list by default and turn every use of it
/// into a report.
///
/// What is deliberately in none of them:
///
/// * `mixed`, which is every type;
/// * `callable`, which is a string, an object or an array depending on the value -- Symfony reached
///   `$callable::class` three times and each one runs;
/// * `iterable`, which is an array or a `Traversable` object;
/// * `void` and `never`, whose appearance means something already went wrong further up, and a
///   second report would be about the first one's cause.
fn refuses(used: UsedAs, kind: BuiltinTy) -> bool {
    match used {
        // Objects only, asked of the class in `refused_object`; and arithmetic, which is
        // `refused_operand`'s, since under `+` it depends on the other operand too.
        UsedAs::Subscripted | UsedAs::AsAString | UsedAs::InArithmetic => false,
        // A string is callable -- `$f = 'strlen'; $f('ab')` -- and so is an array, because
        // `[$object, 'method']` is the other spelling PHP has always taken.
        UsedAs::Invoked => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Null
        ),
        UsedAs::Cloned => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::String
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Array
                | BuiltinTy::Null
        ),
        // Objects are asked in `refused_object`, which refuses every one.
        UsedAs::AsAMethodName => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Array
                | BuiltinTy::Null
        ),
        // `true`, an `int` and a `float` hold no elements and cannot be made to: `Cannot use a
        // scalar value as an array`. A string is asked about its key in `refused_element_write`.
        UsedAs::ElementWritten => {
            matches!(kind, BuiltinTy::Int | BuiltinTy::Float | BuiltinTy::True)
        }
        UsedAs::AppendedTo => matches!(
            kind,
            BuiltinTy::Int | BuiltinTy::Float | BuiltinTy::True | BuiltinTy::String
        ),
        // An array or a `Traversable` and nothing else -- a string is no list of characters here.
        UsedAs::Spread => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::String
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Null
        ),
        UsedAs::Thrown => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::String
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Array
                | BuiltinTy::Null
        ),
        // A *string* names a class -- `$c = 'DateTime'; $c::createFromFormat(...)` runs -- and so
        // does an object. What is left is `Class name must be a valid object or a string`.
        UsedAs::AsAClassName => matches!(
            kind,
            BuiltinTy::Int
                | BuiltinTy::Float
                | BuiltinTy::Bool
                | BuiltinTy::True
                | BuiltinTy::False
                | BuiltinTy::Array
                | BuiltinTy::Null
        ),
    }
}
