//! `no-dead-store` and `no-redundant-variable` on writes mago's variable walker misreads.
//!
//! Both rules share one walker (`variable_usage` in mago-linter), which reads a function body as a
//! straight line of reads and writes to each name. Three shapes of real code it reads wrong, each
//! reported against a real project:
//!
//! - **A variable bound by reference.** `$cursor = &$data; ... $cursor = $value;` writes through to
//!   `$data`, which the caller sees, and the walker reads the last write as never used. Once a name
//!   is bound to something else, or something else to it (`&$x` anywhere in the body), a write to
//!   it is not the variable's own business.
//! - **An element written by destructuring.** `[$row['DAY'], $row['SFX']] = ...` walks the whole
//!   left side as writes, so `$row` is written twice and the first counts as dead -- and the index
//!   in `[$a[$k]] = ...` counts `$k` as written. A variable beneath an access is never what a
//!   store stores into: the access is.
//! - **A write on a branch that is an expression.** `$x = 'a'; $cond && $x = 'b';` takes `'b'` only
//!   when `$cond` holds, and the walker counts arms of `if`, `match` and loops but not the right of
//!   `&&`, `||`, `??`, `and`, `or` or a ternary's branches -- so `'a'` read as overwritten.
//!
//! Each is decided off the finding's own function, and only for a finding: a correct one costs a
//! walk of one body.

use mago_span::{HasSpan, Span};
use mago_syntax::cst::{BinaryOperator, Expression, Node, Program, UnaryPrefixOperator, Variable};

/// A finding of either rule that mago's walker made from one of the shapes above.
pub(super) struct MisreadStore;

/// One mention of the finding's variable in its function.
struct Mention {
    start: u32,
    /// On a branch an expression takes only sometimes: the right of `&&`, `||`, `??`, `and`, `or`,
    /// or a ternary's.
    sometimes: bool,
    /// Inside an access -- `$row['DAY']`, `$a[$k]`, `$o->p` -- rather than the whole of what is
    /// written.
    beneath_an_access: bool,
}

/// What the finding's function says about the variable.
#[derive(Default)]
struct Mentions {
    all: Vec<Mention>,
    by_reference: bool,
}

impl MisreadStore {
    /// Whether the finding of `code` at `span` -- the written variable -- is one of the misread
    /// shapes. A finding this cannot place stands.
    pub(super) fn is<'arena>(
        program: &'arena Program<'arena>,
        text: &str,
        code: &str,
        span: Span,
    ) -> bool {
        let Some(name) = text.get(span.start.offset as usize..span.end.offset as usize) else {
            return false;
        };
        if !name.starts_with('$') {
            return false;
        }
        let Some(scope) = Self::scope_of(program, span) else {
            return false;
        };
        let mentions = Mentions::of(scope, name.as_bytes());
        let Some(at) = mentions
            .all
            .iter()
            .position(|m| m.start == span.start.offset)
        else {
            return false;
        };
        if mentions.all[at].beneath_an_access || mentions.by_reference {
            return true;
        }
        // What overwrote a dead store is the next mention of the name: any read in between would
        // have kept it alive. Beneath an access that mention is a read the walker took for a write
        // (`$k` in `[$a[$k]] = ...`), and on a branch it is a write that only sometimes happens.
        code == "no-dead-store"
            && mentions.all.get(at + 1).is_some_and(|next| {
                next.beneath_an_access || (next.sometimes && !mentions.all[at].sometimes)
            })
    }

    /// The innermost function, method or closure holding `span`. Only nodes holding it are walked
    /// into, so this goes down one path of the tree.
    fn scope_of<'arena>(
        program: &'arena Program<'arena>,
        span: Span,
    ) -> Option<Node<'arena, 'arena>> {
        let mut pending = vec![Node::Program(program)];
        let mut scope = None;
        while let Some(node) = pending.pop() {
            if matches!(node, Node::Function(_) | Node::Method(_) | Node::Closure(_)) {
                scope = Some(node);
            }
            node.visit_children(|child| {
                let held = child.span();
                if held.start.offset <= span.start.offset && span.end.offset <= held.end.offset {
                    pending.push(child);
                }
            });
        }
        scope
    }
}

impl Mentions {
    /// Every mention of `name` in `scope`, in source order, without going into a function, class
    /// or closure body declared inside it -- those are other scopes. An arrow function is not one:
    /// it reads the enclosing variables.
    fn of<'arena>(scope: Node<'arena, 'arena>, name: &[u8]) -> Self {
        let mut found = Self::default();
        let mut pending = Vec::new();
        scope.visit_children(|child| pending.push((child, false, false)));
        while let Some((node, sometimes, beneath)) = pending.pop() {
            match node {
                Node::Function(_)
                | Node::Method(_)
                | Node::Class(_)
                | Node::AnonymousClass(_)
                | Node::Interface(_)
                | Node::Trait(_)
                | Node::Enum(_) => {}
                // Another scope, which sees the variable only through its `use` clause.
                Node::Closure(closure) => {
                    for captured in closure.use_clause.iter().flat_map(|u| u.variables.iter()) {
                        if captured.variable.name == name {
                            found.by_reference |= captured.ampersand.is_some();
                            found.all.push(Mention {
                                start: captured.variable.span.start.offset,
                                sometimes,
                                beneath_an_access: false,
                            });
                        }
                    }
                }
                Node::DirectVariable(variable) if variable.name == name => {
                    found.all.push(Mention {
                        start: variable.span.start.offset,
                        sometimes,
                        beneath_an_access: beneath,
                    });
                }
                Node::UnaryPrefix(prefix) => {
                    if matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                        && Self::names(prefix.operand, name)
                    {
                        found.by_reference = true;
                    }
                    node.visit_children(|child| pending.push((child, sometimes, beneath)));
                }
                Node::Assignment(assignment) => {
                    // `$x = &$y`: the left side is bound to something else from here on.
                    if Self::names(assignment.lhs, name)
                        && matches!(
                            assignment.rhs,
                            Expression::UnaryPrefix(prefix)
                                if matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                        )
                    {
                        found.by_reference = true;
                    }
                    node.visit_children(|child| pending.push((child, sometimes, beneath)));
                }
                Node::Binary(binary) if Self::sometimes_takes_its_right(&binary.operator) => {
                    pending.push((Node::Expression(binary.rhs), true, beneath));
                    pending.push((Node::Expression(binary.lhs), sometimes, beneath));
                }
                Node::Conditional(conditional) => {
                    pending.push((Node::Expression(conditional.r#else), true, beneath));
                    if let Some(then) = conditional.then {
                        pending.push((Node::Expression(then), true, beneath));
                    }
                    pending.push((Node::Expression(conditional.condition), sometimes, beneath));
                }
                Node::ArrayAccess(_)
                | Node::ArrayAppend(_)
                | Node::PropertyAccess(_)
                | Node::NullSafePropertyAccess(_)
                | Node::StaticPropertyAccess(_) => {
                    node.visit_children(|child| pending.push((child, sometimes, true)));
                }
                _ => node.visit_children(|child| pending.push((child, sometimes, beneath))),
            }
        }
        found.all.sort_by_key(|mention| mention.start);
        found
    }

    fn names(expression: &Expression<'_>, name: &[u8]) -> bool {
        matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name == name)
    }

    /// `&&`, `||`, `??`, `and`, `or`: the right side runs only for some values of the left.
    /// Not `xor`, which always evaluates both.
    fn sometimes_takes_its_right(operator: &BinaryOperator<'_>) -> bool {
        matches!(
            operator,
            BinaryOperator::And(_)
                | BinaryOperator::Or(_)
                | BinaryOperator::LowAnd(_)
                | BinaryOperator::LowOr(_)
                | BinaryOperator::NullCoalesce(_)
        )
    }
}
