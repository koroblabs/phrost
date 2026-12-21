//! A `switch` written out as the `match` that means the same.
//!
//! Which shapes qualify is [`phrost_body::switch_convertible_at`]. What is decided here is whether
//! it *means* the same: `switch` compares with `==` and `match` with `===`, so the subject and every
//! label have to be of one kind the two operators agree on.

use phrost_hir::{
    ExprId, FileHir,
    body::{ClassTarget, ExprData, LiteralKind},
};
use phrost_model::{BuiltinTy, Name, TextRange, TextSize};
use phrost_sema::{ClassKind, MemberKind};

use crate::{
    arrow_conversion::keyword_at,
    locals::identity::Spelled,
    references::SentinelReach,
    view::{FOLLOW_LIMIT, IndexView},
};

/// The rewrite of one `switch`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SwitchConversion {
    pub range: TextRange,
    pub text: String,
}

/// What the subject of a `switch` is, where `==` and `===` agree about it.
enum Compared {
    Int,
    String,
    Enum(Name),
}

impl IndexView<'_> {
    /// The `match` the `switch` around `at` could be.
    pub fn switch_conversion_at(&self, at: TextRange) -> Option<SwitchConversion> {
        // A template's text is not the PHP the positions were read from.
        if self.is_template() {
            return None;
        }
        let open = self.current()?;
        let hir = open.hir();
        let found = phrost_body::switch_convertible_at(hir, at)?;

        if hir
            .comment_ranges()
            .iter()
            .any(|comment| found.switch.contains_range(*comment))
        {
            return None;
        }
        // Markup between `?>` and `<?php` is output no statement stands for.
        if self.text_in(found.switch)?.contains("?>") {
            return None;
        }
        // A `match` hands back a value, which a function returning by reference cannot.
        if found.assigns.is_none() && self.returns_by_reference_around(hir, found.switch) {
            return None;
        }
        let compared = self.compared(found.switch.start(), hir, found.subject)?;
        let arms = found.arms.iter().chain([&found.default]);
        if !arms
            .clone()
            .flat_map(|arm| &arm.labels)
            .all(|&label| self.is_a(hir, label, &compared))
        {
            return None;
        }

        let indent = self.indentation_at(found.switch.start());
        // One level as this file writes it: how far in its own `case` stands.
        let step = found
            .arms
            .first()
            .and_then(|arm| arm.labels.first())
            .map(|&label| self.indentation_at(hir.expr(label).range().start()))
            .and_then(|case| case.strip_prefix(&indent).map(str::to_owned))
            .filter(|step| !step.is_empty())
            .unwrap_or_else(|| "    ".to_owned());
        let mut written = match &found.assigns {
            Some(assigns) => format!("{} = ", self.text_in(assigns.target)?),
            None => "return ".to_owned(),
        };
        written.push_str(&format!(
            "match ({}) {{\n",
            self.text_in(hir.expr(found.subject).range())?
        ));
        for arm in arms {
            // `break 2;` leaves more than the `switch`.
            if let Some(leave) = arm.leave
                && !self
                    .text_in(leave)?
                    .get("break".len()..)?
                    .trim_start()
                    .starts_with(';')
            {
                return None;
            }
            let statement = self.text_in(arm.statement)?.strip_suffix(';')?;
            let value = match &found.assigns {
                Some(assigns) => statement
                    .strip_prefix(self.text_in(assigns.target)?)?
                    .trim_start()
                    .strip_prefix('=')?,
                None => statement.get("return".len()..)?,
            };
            let labels = match arm.labels.is_empty() {
                true => "default".to_owned(),
                false => arm
                    .labels
                    .iter()
                    .map(|&label| self.text_in(hir.expr(label).range()))
                    .collect::<Option<Vec<_>>>()?
                    .join(", "),
            };
            written.push_str(&format!("{indent}{step}{labels} => {},\n", value.trim()));
        }
        written.push_str(&format!("{indent}}};"));
        Some(SwitchConversion {
            range: found.switch,
            text: written,
        })
    }

    /// What `subject` is, when it is exactly one kind the two comparisons agree on.
    fn compared(&self, at: TextSize, hir: &FileHir, subject: ExprId) -> Option<Compared> {
        // A docblock is all that types an unhinted parameter, and PHP holds no caller to it.
        if let ExprData::Variable { name, .. } = hir.expr(subject)
            && is_unhinted_parameter(hir, at, name)
        {
            return None;
        }
        let path = phrost_body::value_path_of(hir, subject)?;
        let held = self.resolve_path(at, hir, &path, FOLLOW_LIMIT)?;
        if self.null_reach_of(hir, &held) != SentinelReach::Impossible {
            return None;
        }
        if let Some(builtin) = self.scalar_named(hir, &held) {
            return match builtin.unrefined() {
                BuiltinTy::Int => Some(Compared::Int),
                BuiltinTy::String => Some(Compared::String),
                _ => None,
            };
        }
        // A union of an enum and anything else still names the enum as its class.
        if self.union_operands(at, hir, &held).is_some() {
            return None;
        }
        let class = self.class_of_held(at, hir, &held)?;
        let header = self.class_header(class.as_str())?;
        (header.kind == ClassKind::Enum).then_some(Compared::Enum(header.fqn))
    }

    /// Whether a case label is a value of the subject's kind that only `===` equals.
    fn is_a(&self, hir: &FileHir, label: ExprId, compared: &Compared) -> bool {
        match compared {
            Compared::Int => matches!(self.literal_value(hir, label), Some(Spelled::Int(_))),
            // Two numeric strings are compared as numbers: `"1" == "01"`.
            Compared::String => {
                matches!(
                    hir.expr(label),
                    ExprData::Literal {
                        kind: LiteralKind::String,
                        ..
                    }
                ) && matches!(
                    self.literal_value(hir, label),
                    Some(Spelled::String(text)) if !is_numeric(text)
                )
            }
            Compared::Enum(enumeration) => {
                let ExprData::ClassConstAccess {
                    class: class @ (ClassTarget::Named(_) | ClassTarget::Relative { .. }),
                    name: Some(name),
                    range,
                    ..
                } = hir.expr(label)
                else {
                    return false;
                };
                self.class_of_scope(range.start(), hir, *class)
                    .and_then(|class| self.class_header(class.as_str()))
                    .is_some_and(|header| header.fqn == *enumeration)
                    // A plain constant of an enum may hold anything.
                    && self
                        .members(enumeration.as_str())
                        .members()
                        .iter()
                        .any(|member| member.row.kind == MemberKind::EnumCase && member.name == *name)
            }
        }
    }

    /// Whether a method, function or closure around `switch` is declared `function &`.
    fn returns_by_reference_around(&self, hir: &FileHir, switch: TextRange) -> bool {
        let around = |body: Option<phrost_hir::BodyId>| {
            body.is_some_and(|body| hir.body(body).range.contains_range(switch))
        };
        // A member records no flag, so the `&` is read where it is written, before the name.
        let ampersand_before = |name: TextRange| {
            self.current()
                .and_then(|open| open.text().get(..usize::from(name.start())))
                .is_some_and(|before| before.trim_end().ends_with('&'))
        };
        let method = hir.classes().any(|(_, class)| {
            hir.member_list(class.members).iter().any(|&id| {
                let member = hir.member(id);
                around(member.body) && ampersand_before(member.name_range)
            })
        });
        let function = hir
            .functions()
            .any(|(_, function)| function.returns_by_reference && around(function.body));
        let mut closure = false;
        phrost_body::visit_every_expression(hir, &mut |hir, expr| {
            let ExprData::Closure { body, range, .. } = hir.expr(expr) else {
                return;
            };
            if !around(Some(*body)) {
                return;
            }
            let header = TextRange::new(range.start(), hir.body(*body).range.start());
            closure |= self.text_in(header).is_some_and(|header| {
                keyword_at(header).is_some_and(|at| {
                    header[at + "function".len()..]
                        .trim_start()
                        .starts_with('&')
                })
            });
        });
        method || function || closure
    }
}

/// Whether `name` is a parameter, with no native type, of a declaration around `at`.
fn is_unhinted_parameter(hir: &FileHir, at: TextSize, name: &Name) -> bool {
    let unhinted = |params, body: Option<phrost_hir::BodyId>| {
        body.is_some_and(|body| hir.body(body).range.contains(at))
            && hir.param_list(params).iter().any(|&param| {
                let param = hir.param(param);
                param.name == *name && param.type_ref.is_none()
            })
    };
    let mut found = hir
        .functions()
        .any(|(_, function)| unhinted(function.params, function.body))
        || hir.classes().any(|(_, class)| {
            hir.member_list(class.members).iter().any(|&id| {
                let member = hir.member(id);
                unhinted(member.params, member.body)
            })
        });
    phrost_body::visit_every_expression(hir, &mut |hir, expr| {
        if let ExprData::Closure { params, body, .. } = hir.expr(expr) {
            found |= unhinted(*params, Some(*body));
        }
    });
    found
}

/// Whether PHP reads this string as a number when it compares it with another.
fn is_numeric(text: &str) -> bool {
    let number = text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    // The character test keeps out `inf` and `nan`, which Rust reads and PHP does not.
    number
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte))
        && number.parse::<f64>().is_ok()
}
