//! What an untyped private property holds, read off every write its class makes.
//!
//! `private $slot;` beside `$this->slot = $slot;` in a constructor taking `Slot $slot` is how PHP
//! was written for the twenty years before promotion, and it said nothing at all: the property had
//! no type, so `$this->slot->` offered nothing and every chain through it was unjudged. PHPStan reads
//! the same property as `mixed`; its `inferPrivatePropertyTypeFromConstructor` looks at the
//! constructor only, and an untyped method returning the property is `mixed` again.
//!
//! # Why a private property can be read this way and the others cannot
//!
//! PHP lets only the declaring class write a private property, so every write is in the class body
//! being lowered right now -- the type is the union of the default (or the `null` an untyped
//! property starts as) and every value written. A protected or public property can be written by a
//! subclass or a caller in another file, where no union built here can see, so those are left to
//! what they declare -- except a protected one in a final or anonymous class, which nothing can
//! extend.
//!
//! # All or nothing, in the direction that matters
//!
//! The answer *adds* a claim, so a write this misses makes the type too narrow -- the opposite of
//! the text scans in `own_arguments.rs` and `reference_writes.rs`, whose misses only cost a finding.
//! So it is a walk of the tree, and every way of writing the name it does not read refuses the
//! property: an increment, a reference taken, a `foreach` or `list()` target, an `unset`, a
//! by-reference builtin handed it, a compound assignment other than `.=`, a value whose type is not
//! named outright. A write through a dynamic name -- `$this->$field = ...` -- could be any of them,
//! and refuses every property of the class.
//!
//! What is deliberately not modelled: a trait the class uses writing the property (a trait's methods
//! are lowered with the trait), and a closure bound into the class from outside. Both are rare
//! enough that refusing every class that uses a trait would cost far more than it saves.
//!
//! The result is stored the way a body-read return is: in the docblock slot, marked as read off the
//! body, so the runtime is never said to enforce it and an assignment is never judged against it.

use mago_syntax::cst::{
    Access, AnonymousClass, ArrowFunction, Assignment, AssignmentOperator, BinaryOperator,
    ClassLikeMember, ClassLikeMemberSelector, Closure, Expression, Foreach, ForeachTarget,
    FunctionCall, Literal, MethodBody, Sequence, Statement, UnaryPostfix, UnaryPrefix,
    UnaryPrefixOperator, Unset, Variable,
};
use mago_syntax::walker::Walker;
use phrost_hir::{
    ClassId, ClassKind, DefaultLiteral, MemberId, MemberKind, TypeRefData, TypeRefId,
};
use phrost_model::{BuiltinTy, Visibility};
use phrost_syntax::identifier_text;

use crate::lowerer::Lowerer;

/// Builtins that write back through an argument, by the name PHP calls them. A private property
/// handed to one of these is replaced by whatever it puts there.
const BY_REFERENCE: &[&str] = &[
    "preg_match",
    "preg_match_all",
    "preg_replace",
    "preg_replace_callback",
    "str_replace",
    "str_ireplace",
    "array_push",
    "array_pop",
    "array_shift",
    "array_unshift",
    "array_splice",
    "array_walk",
    "array_walk_recursive",
    "array_multisort",
    "sort",
    "rsort",
    "usort",
    "uasort",
    "uksort",
    "ksort",
    "krsort",
    "asort",
    "arsort",
    "natsort",
    "natcasesort",
    "shuffle",
    "settype",
    "parse_str",
    "end",
    "reset",
    "next",
    "prev",
    "each",
    "openssl_sign",
    "exec",
    "similar_text",
    "mb_parse_str",
    "getimagesize",
    "stream_select",
    "socket_select",
];

/// One write of a property, as the class wrote it.
enum Written<'a, 'p> {
    /// `->name = value` or `->name ??= value`, in the method at this index of the walk, outside any
    /// closure -- so a variable in the value is that method's.
    Value {
        value: &'a Expression<'p>,
        method: Option<usize>,
    },
    /// `->name[...] = ...`: whatever it held, it is an array after.
    Element,
    /// `->name .= ...`, which leaves a string.
    Concat,
}

/// Every write the walk found, by property name, and the names it found written some other way.
#[derive(Default)]
struct Writes<'a, 'p> {
    written: Vec<(&'p [u8], Written<'a, 'p>)>,
    refused: Vec<&'p [u8]>,
    /// A write through a name the tree does not hold, which could be any property.
    dynamic: bool,
    /// The method being walked, as an index into the class's methods.
    method: Option<usize>,
    /// How many closures, arrow functions and anonymous classes the walk is inside: a variable
    /// there is not the method's, and `$this` in an anonymous class is another object.
    nested: u32,
    /// Variables a method writes, which then no longer hold what its parameter list says.
    reassigned: Vec<(usize, &'p [u8])>,
}

impl<'a, 'p> Writes<'a, 'p> {
    fn assigned(&mut self, assignment: &'a Assignment<'p>) {
        match assignment.lhs {
            Expression::Variable(Variable::Direct(variable)) => self.reassign(variable.name),
            Expression::Access(Access::Property(access)) => match &access.property {
                ClassLikeMemberSelector::Identifier(name) => {
                    let written = match (&assignment.operator, self.nested) {
                        // In a closure or an anonymous class the value is read in another scope,
                        // and `$this` may be another object: refused rather than guessed.
                        (_, 1..) => None,
                        (AssignmentOperator::Assign(_) | AssignmentOperator::Coalesce(_), _) => {
                            Some(Written::Value {
                                value: assignment.rhs,
                                method: self.method,
                            })
                        }
                        (AssignmentOperator::Concat(_), _) => Some(Written::Concat),
                        _ => None,
                    };
                    match written {
                        Some(written) => self.written.push((name.value, written)),
                        None => self.refused.push(name.value),
                    }
                }
                _ => self.dynamic = true,
            },
            Expression::ArrayAccess(_) | Expression::ArrayAppend(_) => {
                if let Some(name) = self.element_base(assignment.lhs) {
                    match self.nested {
                        0 => self.written.push((name, Written::Element)),
                        _ => self.refused.push(name),
                    }
                }
            }
            other => self.refuse_target(other),
        }
    }

    /// The property at the bottom of `->name[a][b]`, or `None` for anything else.
    fn element_base(&mut self, expression: &'a Expression<'p>) -> Option<&'p [u8]> {
        let mut at = expression;
        loop {
            at = match at {
                Expression::ArrayAccess(access) => access.array,
                Expression::ArrayAppend(append) => append.array,
                Expression::Access(Access::Property(access)) => {
                    return match &access.property {
                        ClassLikeMemberSelector::Identifier(name) => Some(name.value),
                        _ => {
                            self.dynamic = true;
                            None
                        }
                    };
                }
                _ => return None,
            };
        }
    }

    /// A position that writes whatever it is handed some way this does not read.
    fn refuse_target(&mut self, expression: &'a Expression<'p>) {
        match expression {
            Expression::Variable(Variable::Direct(variable)) => self.reassign(variable.name),
            Expression::Parenthesized(inner) => self.refuse_target(inner.expression),
            Expression::Array(array) => {
                for element in array.elements.iter() {
                    self.refuse_element(element);
                }
            }
            Expression::LegacyArray(array) => {
                for element in array.elements.iter() {
                    self.refuse_element(element);
                }
            }
            Expression::List(list) => {
                for element in list.elements.iter() {
                    self.refuse_element(element);
                }
            }
            _ => {
                if let Some(name) = self.element_base(expression) {
                    self.refused.push(name);
                }
            }
        }
    }

    fn refuse_element(&mut self, element: &'a mago_syntax::cst::ArrayElement<'p>) {
        match element {
            mago_syntax::cst::ArrayElement::Value(value) => self.refuse_target(value.value),
            mago_syntax::cst::ArrayElement::KeyValue(pair) => self.refuse_target(pair.value),
            _ => {}
        }
    }

    fn reassign(&mut self, name: &'p [u8]) {
        if let Some(method) = self.method {
            self.reassigned.push((method, name));
        }
    }
}

/// The walk, with nothing of its own: what it finds goes into [`Writes`].
struct PropertyWrites;

impl<'a, 'p> Walker<'a, 'p, Writes<'a, 'p>> for PropertyWrites {
    fn walk_in_assignment(&self, assignment: &'a Assignment<'p>, writes: &mut Writes<'a, 'p>) {
        writes.assigned(assignment);
    }

    fn walk_in_unary_prefix(&self, unary: &'a UnaryPrefix<'p>, writes: &mut Writes<'a, 'p>) {
        if matches!(
            unary.operator,
            UnaryPrefixOperator::PreIncrement(_)
                | UnaryPrefixOperator::PreDecrement(_)
                | UnaryPrefixOperator::Reference(_)
        ) {
            writes.refuse_target(unary.operand);
        }
    }

    fn walk_in_unary_postfix(&self, unary: &'a UnaryPostfix<'p>, writes: &mut Writes<'a, 'p>) {
        writes.refuse_target(unary.operand);
    }

    fn walk_in_foreach(&self, foreach: &'a Foreach<'p>, writes: &mut Writes<'a, 'p>) {
        match &foreach.target {
            ForeachTarget::Value(target) => writes.refuse_target(target.value),
            ForeachTarget::KeyValue(target) => {
                writes.refuse_target(target.key);
                writes.refuse_target(target.value);
            }
        }
    }

    fn walk_in_unset(&self, unset: &'a Unset<'p>, writes: &mut Writes<'a, 'p>) {
        for value in unset.values.iter() {
            writes.refuse_target(value);
        }
    }

    fn walk_in_function_call(&self, call: &'a FunctionCall<'p>, writes: &mut Writes<'a, 'p>) {
        let Expression::Identifier(name) = call.function else {
            return;
        };
        let written = identifier_text(name.value());
        let short = written.rsplit('\\').next().unwrap_or(&written);
        if !BY_REFERENCE
            .iter()
            .any(|known| short.eq_ignore_ascii_case(known))
        {
            return;
        }
        for argument in call.argument_list.arguments.iter() {
            let value = match argument {
                mago_syntax::cst::Argument::Positional(positional) => positional.value,
                mago_syntax::cst::Argument::Named(named) => named.value,
            };
            writes.refuse_target(value);
        }
    }

    fn walk_in_closure(&self, _: &'a Closure<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested += 1;
    }

    fn walk_out_closure(&self, _: &'a Closure<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested -= 1;
    }

    fn walk_in_arrow_function(&self, _: &'a ArrowFunction<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested += 1;
    }

    fn walk_out_arrow_function(&self, _: &'a ArrowFunction<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested -= 1;
    }

    fn walk_in_anonymous_class(&self, _: &'a AnonymousClass<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested += 1;
    }

    fn walk_out_anonymous_class(&self, _: &'a AnonymousClass<'p>, writes: &mut Writes<'a, 'p>) {
        writes.nested -= 1;
    }
}

impl<'p> Lowerer<'_, 'p> {
    /// Gives each untyped private property of `class` the union of what the class writes into it.
    ///
    /// Run after every member is lowered, because a written parameter's type is read off the
    /// method's lowered parameter -- the same type reference, not a second one for the same text.
    pub(crate) fn infer_untyped_properties<'a>(
        &mut self,
        class: ClassId,
        members: &'a Sequence<'p, ClassLikeMember<'p>>,
        member_ids: &[MemberId],
    ) {
        let owner = self.builder.class(class);
        if owner.kind != ClassKind::Class {
            return;
        }
        // A final class has no subclass to write a protected property, so it is private in all but
        // name -- and an anonymous class cannot be extended either.
        let sealed = owner.modifiers.is_final || owner.is_anonymous;
        let candidates: Vec<MemberId> = member_ids
            .iter()
            .copied()
            .filter(|&id| {
                let member = self.builder.member(id);
                member.kind == MemberKind::Property
                    && (member.visibility == Visibility::Private
                        || (sealed && member.visibility == Visibility::Protected))
                    && member.type_ref.is_none()
                    && member.doc_type_ref.is_none()
                    && !member.from_docblock
                    && !member.modifiers.is_static()
                    && member.hooks.is_empty()
            })
            .collect();
        if candidates.is_empty() {
            return;
        }

        // Each concrete method beside the member it was lowered into, for its parameters.
        let methods: Vec<(&'a mago_syntax::cst::Method<'p>, Option<MemberId>)> = members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::Method(method) => Some(method),
                _ => None,
            })
            .map(|method| {
                let name = identifier_text(method.name.value);
                let lowered = member_ids.iter().copied().find(|&id| {
                    let member = self.builder.member(id);
                    member.kind == MemberKind::Method
                        && !member.from_docblock
                        && member.name.as_str().eq_ignore_ascii_case(&name)
                });
                (method, lowered)
            })
            .collect();

        let mut writes = Writes::default();
        for (index, (method, _)) in methods.iter().enumerate() {
            if let MethodBody::Concrete(block) = &method.body {
                writes.method = Some(index);
                PropertyWrites.walk_block(block, &mut writes);
            }
        }
        writes.method = None;
        if writes.dynamic {
            return;
        }

        let constructor = methods.iter().find_map(|(method, _)| {
            match identifier_text(method.name.value).eq_ignore_ascii_case("__construct") {
                true => match &method.body {
                    MethodBody::Concrete(block) => Some(block),
                    MethodBody::Abstract(_) => None,
                },
                false => None,
            }
        });

        for id in candidates {
            let name = self.builder.member(id).name.clone();
            let bytes = name.as_str().as_bytes();
            if writes.refused.contains(&bytes) {
                continue;
            }
            let found: Vec<&Written<'a, 'p>> = writes
                .written
                .iter()
                .filter(|(written, _)| *written == bytes)
                .map(|(_, written)| written)
                .collect();
            if found.is_empty() {
                continue;
            }

            let mut operands: Vec<TypeRefId> = Vec::new();
            let member = self.builder.member(id);
            let start = match (member.has_default, member.default_literal) {
                (true, Some(literal)) => Some(Self::literal_builtin(literal)),
                // A default that is not a literal -- a constant, an expression -- says a type only
                // after resolution, and the union would be missing it.
                (true, None) => continue,
                // An untyped property starts as `null` -- unless the constructor's own top level
                // writes it first, which is before anything else can read it.
                (false, _) => {
                    (!Self::constructor_writes(constructor, bytes)).then_some(BuiltinTy::Null)
                }
            };
            if let Some(builtin) = start {
                operands.push(self.builder.add_type_ref(TypeRefData::Builtin(builtin)));
            }

            let mut readable = true;
            for written in found {
                let id = match written {
                    Written::Element => Some(
                        self.builder
                            .add_type_ref(TypeRefData::Builtin(BuiltinTy::Array)),
                    ),
                    Written::Concat => Some(
                        self.builder
                            .add_type_ref(TypeRefData::Builtin(BuiltinTy::String)),
                    ),
                    Written::Value { value, method } => {
                        self.written_value_type(value, *method, &methods, &writes.reassigned)
                    }
                };
                let Some(id) = id else {
                    readable = false;
                    break;
                };
                if !operands
                    .iter()
                    .any(|seen| self.same_written_type(*seen, id))
                {
                    operands.push(id);
                }
            }
            if !readable {
                continue;
            }

            let inferred = match operands.as_slice() {
                [] => continue,
                [one] => *one,
                _ => {
                    let parts = self.builder.alloc_type_ref_list(&operands);
                    self.builder.add_type_ref(TypeRefData::Union(parts))
                }
            };
            let member = self.builder.member_mut(id);
            member.doc_type_ref = Some(inferred);
            member.type_from_body = true;
        }
    }

    /// Whether the constructor's own top level assigns `name` on `$this`, before any branch.
    fn constructor_writes(constructor: Option<&mago_syntax::cst::Block<'_>>, name: &[u8]) -> bool {
        constructor.is_some_and(|block| {
            block.statements.iter().any(|statement| {
                let Statement::Expression(statement) = statement else {
                    return false;
                };
                let Expression::Assignment(assignment) = statement.expression else {
                    return false;
                };
                let Expression::Access(Access::Property(access)) = assignment.lhs else {
                    return false;
                };
                matches!(assignment.operator, AssignmentOperator::Assign(_))
                    && matches!(access.object, Expression::Variable(Variable::Direct(this)) if this.name == b"$this")
                    && matches!(&access.property, ClassLikeMemberSelector::Identifier(written) if written.value == name)
            })
        })
    }

    fn literal_builtin(literal: DefaultLiteral) -> BuiltinTy {
        match literal {
            DefaultLiteral::Int => BuiltinTy::Int,
            DefaultLiteral::Float => BuiltinTy::Float,
            DefaultLiteral::String => BuiltinTy::String,
            DefaultLiteral::True | DefaultLiteral::False => BuiltinTy::Bool,
            DefaultLiteral::Null => BuiltinTy::Null,
            DefaultLiteral::Array => BuiltinTy::Array,
        }
    }

    /// The type one written value names outright, or `None` -- which refuses the property.
    fn written_value_type(
        &mut self,
        value: &Expression<'p>,
        method: Option<usize>,
        methods: &[(&mago_syntax::cst::Method<'p>, Option<MemberId>)],
        reassigned: &[(usize, &'p [u8])],
    ) -> Option<TypeRefId> {
        if let Some(data) = self.returned_type(value) {
            return Some(self.builder.add_type_ref(data));
        }
        let builtin = match value {
            Expression::Parenthesized(inner) => {
                return self.written_value_type(inner.expression, method, methods, reassigned);
            }
            Expression::Literal(literal) => match literal {
                Literal::String(_) => BuiltinTy::String,
                Literal::Integer(_) => BuiltinTy::Int,
                Literal::Float(_) => BuiltinTy::Float,
                Literal::True(_) | Literal::False(_) => BuiltinTy::Bool,
                Literal::Null(_) => BuiltinTy::Null,
            },
            Expression::CompositeString(_) => BuiltinTy::String,
            Expression::Array(_) | Expression::LegacyArray(_) => BuiltinTy::Array,
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::StringCast(..) | UnaryPrefixOperator::BinaryCast(..) => {
                    BuiltinTy::String
                }
                UnaryPrefixOperator::IntCast(..) | UnaryPrefixOperator::IntegerCast(..) => {
                    BuiltinTy::Int
                }
                UnaryPrefixOperator::FloatCast(..)
                | UnaryPrefixOperator::DoubleCast(..)
                | UnaryPrefixOperator::RealCast(..) => BuiltinTy::Float,
                UnaryPrefixOperator::BoolCast(..)
                | UnaryPrefixOperator::BooleanCast(..)
                | UnaryPrefixOperator::Not(_) => BuiltinTy::Bool,
                UnaryPrefixOperator::ArrayCast(..) => BuiltinTy::Array,
                _ => return None,
            },
            Expression::Binary(binary) => match binary.operator {
                BinaryOperator::StringConcat(_) => BuiltinTy::String,
                _ => return None,
            },
            Expression::Variable(Variable::Direct(variable)) => {
                return self.written_parameter_type(variable.name, method?, methods, reassigned);
            }
            _ => return None,
        };
        Some(self.builder.add_type_ref(TypeRefData::Builtin(builtin)))
    }

    /// The type a method's own parameter holds when it is written to a property unchanged.
    fn written_parameter_type(
        &mut self,
        name: &[u8],
        method: usize,
        methods: &[(&mago_syntax::cst::Method<'p>, Option<MemberId>)],
        reassigned: &[(usize, &'p [u8])],
    ) -> Option<TypeRefId> {
        if reassigned.contains(&(method, name)) {
            return None;
        }
        let lowered = methods.get(method)?.1?;
        let params = self.builder.member(lowered).params;
        let wanted = std::str::from_utf8(name).ok()?.trim_start_matches('$');
        let param = self
            .builder
            .params_in(params)
            .find(|param| param.name.as_str() == wanted)?;
        if param.is_variadic || param.by_reference {
            return None;
        }
        let ty = param.doc_type_ref.or(param.type_ref)?;
        let implicitly_null = param.default_literal == Some(DefaultLiteral::Null);
        if implicitly_null && !self.admits_null(ty, true) {
            return Some(self.with_the_null(ty));
        }
        Some(ty)
    }
}
