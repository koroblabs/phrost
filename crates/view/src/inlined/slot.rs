//! What a place in the code lets stand in it, and what an expression has to be written as there.
//!
//! A name and a call bind tighter than anything, and the expression put where one was may not.
//! Read off the text on either side: what matters is the characters the expression will touch.

use phrost_hir::{ExprId, body::ExprData};
use phrost_model::{TextRange, TextSize};

use crate::detached_code::Code;

/// What stands around a place an expression goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    /// Fenced off on both sides: a whole argument, a returned value, a statement.
    Open,
    /// Beside nothing that binds tighter than `&&` does.
    Condition,
    /// An operand of something.
    Operand,
    /// An operand touching the `.` beside it, which a digit would make a number with.
    Joined,
    /// Left of an `instanceof`, where PHP takes no value written out.
    Tested,
    /// Something is reached through it: `->`, `::`, `[`.
    Base,
    /// It is called.
    Called,
    /// Between the braces of a string.
    Braced,
    /// Only a variable can stand here.
    Name,
    /// Only a variable, and `$this` is not one of them: a closure's `use`.
    Captured,
    /// In a closure that sees `$this` and no other variable from outside.
    OutOfReach,
}

/// How tightly an expression holds together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    This,
    Variable,
    /// A call or an access: more can be reached through it as it is.
    Postfix,
    /// A literal or a constant.
    Atom,
    /// An operator that binds tighter than `&&`.
    Operator,
    Loose,
    /// `and`, `or`, `xor`: looser than an assignment.
    Loosest,
}

impl Slot {
    /// `text` as it has to be written here. `None` where it cannot be.
    pub fn written(self, shape: Shape, text: &str) -> Option<String> {
        let as_it_is = match (self, shape) {
            (Self::OutOfReach, shape) => return (shape == Shape::This).then(|| text.to_owned()),
            (Self::Captured, shape) => return (shape == Shape::Variable).then(|| text.to_owned()),
            (_, Shape::This | Shape::Variable) => true,
            (Self::Name, _) => return None,
            (Self::Braced, _) => {
                let fits = shape == Shape::Postfix && text.starts_with('$');
                return fits.then(|| text.to_owned());
            }
            (Self::Tested, shape) if shape != Shape::Postfix => return None,
            (Self::Called, _) | (_, Shape::Loosest) => false,
            (Self::Open, _) => true,
            // `$a -$b` with a `-1` for the second is a decrement.
            _ if text.starts_with(['-', '+', '&']) => false,
            (Self::Base, shape) => shape == Shape::Postfix,
            (Self::Condition, shape) => shape != Shape::Loose,
            (Self::Joined, _)
                if text.starts_with(|ch: char| ch.is_ascii_digit())
                    || text.ends_with(|ch: char| ch.is_ascii_digit()) =>
            {
                false
            }
            (Self::Operand | Self::Joined | Self::Tested, shape) => {
                matches!(shape, Shape::Postfix | Shape::Atom)
            }
        };
        Some(match as_it_is {
            true => text.to_owned(),
            false => format!("({text})"),
        })
    }
}

impl Code<'_> {
    pub(super) fn shape_of(&self, expr: ExprId) -> Shape {
        let data = self.hir.expr(expr);
        let is_loosest = || {
            ["and", "or", "xor"]
                .iter()
                .any(|word| self.holds_word(data.range(), word))
        };
        match data {
            ExprData::Variable { name, .. } if name.as_str() == "this" => Shape::This,
            ExprData::Variable { .. } => Shape::Variable,
            ExprData::Index { .. }
            | ExprData::PropertyAccess { .. }
            | ExprData::StaticPropertyAccess { .. }
            | ExprData::MethodCall { .. }
            | ExprData::StaticCall { .. }
            | ExprData::FunctionCall { .. }
            | ExprData::IndirectCall { .. } => Shape::Postfix,
            ExprData::Literal { .. }
            | ExprData::ArrayLiteral { .. }
            | ExprData::ClassConstAccess { .. }
            | ExprData::ConstantAccess { .. }
            | ExprData::CallableMember { .. }
            | ExprData::CallableFunction { .. }
            | ExprData::New { .. }
            | ExprData::Match { .. } => Shape::Atom,
            // `isset(...)` and `$x === null` alike.
            _ if is_loosest() => Shape::Loosest,
            ExprData::NullTest { .. }
            | ExprData::BoolTest { .. }
            | ExprData::Not { .. }
            | ExprData::Instanceof { .. }
            | ExprData::Comparison { .. }
            | ExprData::Arithmetic { .. }
            | ExprData::Operator { .. }
            | ExprData::Signed { .. }
            | ExprData::Cloned { .. }
            | ExprData::Cast { .. } => Shape::Operator,
            _ => Shape::Loose,
        }
    }

    /// What stands around `range`.
    pub(super) fn slot_around(&self, range: TextRange) -> Slot {
        let start = usize::from(range.start());
        let end = usize::from(range.end());
        if self.inside_a_string(range) {
            return match self.text[..start].ends_with('{') {
                true => Slot::Braced,
                false => Slot::Name,
            };
        }
        let before = &self.text[..self.before_blank(start)];
        let after = &self.text[self.past_blank(end)..];
        let word = |word: &str| {
            before
                .strip_suffix(word)
                .is_some_and(|rest| !rest.ends_with(|ch: char| ch.is_alphanumeric() || ch == '_'))
        };
        let is_whole = after.starts_with([',', ')']);
        // `isset($order)` takes no call and no literal, and `isset($order->lines)` is another slot.
        let is_asked_if_set = is_whole
            && before.strip_suffix('(').is_some_and(|rest| {
                let rest = rest.trim_end().to_ascii_lowercase();
                rest.ends_with("isset") || rest.ends_with("unset")
            });
        let touches_a_word =
            self.text[..start].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_');
        let by_reference = before.ends_with('&') && !before.ends_with("&&");
        if by_reference
            || is_asked_if_set
            || touches_a_word
            || before.ends_with("->")
            || before.ends_with("::")
            || before.ends_with('$')
            || word("new")
            || word("instanceof")
        {
            return Slot::Name;
        }
        if after.starts_with('(') {
            return Slot::Called;
        }
        if ["->", "?->", "::", "["]
            .iter()
            .any(|of| after.starts_with(of))
        {
            return Slot::Base;
        }
        if after.starts_with("instanceof") {
            return Slot::Tested;
        }
        // Right of an assignment, and not of the `==`, `<=` and `!=` that end the same way.
        let is_assigned = before.strip_suffix('=').is_some_and(|rest| {
            !rest.ends_with(['=', '!', '<', '>']) || rest.ends_with("<<") || rest.ends_with(">>")
        });
        let opens = before.is_empty()
            || before.ends_with(['(', ',', '[', '{', '}', ';'])
            || before.ends_with("=>")
            || is_assigned
            || word("return")
            || word("echo");
        let closes = after.is_empty() || after.starts_with([',', ')', ']', ';', '}']);
        if opens && closes {
            return Slot::Open;
        }
        let in_a_condition = |at: &str, side: fn(&str, &str) -> bool| {
            ["&&", "||", "?", ":"].iter().any(|of| side(at, of))
        };
        let opens = opens || in_a_condition(before, |at, of| at.ends_with(of));
        let closes = closes || in_a_condition(after, |at, of| at.starts_with(of));
        match opens && closes && !after.starts_with("??") && !before.ends_with("??") {
            true => Slot::Condition,
            false if self.text[..start].ends_with('.') || self.text[end..].starts_with('.') => {
                Slot::Joined
            }
            false => Slot::Operand,
        }
    }

    /// The end of the code written before `at`, white space and comments left out.
    pub(super) fn before_blank(&self, mut at: usize) -> usize {
        loop {
            at = self.text[..at].trim_end().len();
            // A `//` comment may hold the line break that ends it.
            let comment = self.hir.comment_ranges().iter().find(|comment| {
                let start = usize::from(comment.start());
                start < at && at <= usize::from(comment.end())
            });
            match comment {
                Some(comment) => at = usize::from(comment.start()),
                None => return at,
            }
        }
    }

    pub(super) fn text_range(&self, from: usize, to: usize) -> Option<TextRange> {
        Some(TextRange::new(
            TextSize::try_from(from).ok()?,
            TextSize::try_from(to).ok()?,
        ))
    }
}
