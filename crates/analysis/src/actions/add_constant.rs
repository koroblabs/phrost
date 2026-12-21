//! Declaring the class constant or enum case an access reaches for and nothing declares.
//!
//! The sibling of [`super::add_property`], for `undefined-constant` on the project's own class.
//! Whose it is and which of the two is
//! [`missing_constant`](phrost_view::IndexView::missing_constant); this chooses the value and
//! places the line -- after the last declaration of its kind, or first in the body.
//!
//! A constant has to have a value and none is known, so it is the empty string. A backed case's is
//! the one the other cases point to: the next integer, or its name in the spelling they use.
//!
//! Not preferred and not [`super::Offer::unattended`]: the other repair is a typo.

use phrost_model::{TextRange, TextSize, Visibility};
use phrost_view::missing_constant::{CaseBacking, MissingConstant, MissingDeclaration};

use super::{
    ActionKind, ActionSubject, CodeAction, FileEdits, Offer, OtherFile, SubjectSites, TextEdit,
    add_method::AddMissingMethod,
};
use crate::diagnostics::member::UNDEFINED_CONSTANT;

pub(super) struct AddMissingConstant;

impl Offer for AddMissingConstant {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::MemberAccess
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        for access in sites.accesses() {
            let Some(missing) = view.missing_constant(access) else {
                continue;
            };
            // What the check stays quiet about is not repaired: the file asked whether it exists.
            if view.member_existence_checked(access.range.start(), access.name.as_str())
                || view
                    .class_constant_existence_checked(missing.class.as_str(), access.name.as_str())
            {
                continue;
            }
            let here = Some(missing.file) == view.current_file_id();
            let Some(text) = AddMissingMethod::text_of(sites, missing.file) else {
                continue;
            };
            let Some(edit) = Self::written(&text, &missing) else {
                continue;
            };
            let what = match missing.declaration {
                MissingDeclaration::Constant { .. } => "constant",
                MissingDeclaration::Case { .. } => "case",
            };
            out.push(CodeAction {
                title: format!(
                    "Add {what} {} to {}",
                    missing.name,
                    phrost_model::short_name(missing.class.as_str())
                ),
                edits: match here {
                    true => vec![edit.clone()],
                    false => Vec::new(),
                },
                preferred: false,
                kind: ActionKind::QuickFix,
                fixes: Some(UNDEFINED_CONSTANT),
                elsewhere: match here {
                    true => Vec::new(),
                    false => vec![FileEdits {
                        file: OtherFile::Indexed(missing.file),
                        edits: vec![edit],
                    }],
                },
                creates: None,
            });
        }
    }
}

impl AddMissingConstant {
    /// The edit that declares it in `text`, the file declaring its class -- or `None` when that
    /// text no longer reads as the index says it does, or no value can be chosen.
    fn written(text: &str, missing: &MissingConstant) -> Option<TextEdit> {
        let slice =
            |range: TextRange| text.get(usize::from(range.start())..usize::from(range.end()));
        let short = phrost_model::short_name(missing.class.as_str());
        if !slice(missing.class_name_range)?.eq_ignore_ascii_case(short) {
            return None;
        }
        let class_end = usize::from(missing.class_range.end());
        let closes = text.get(..class_end)?.rfind('}')?;
        let name_end = usize::from(missing.class_name_range.end());
        let opens = name_end + text.get(name_end..closes)?.find('{')?;

        let line = Self::line(text, missing)?;
        let class_indent =
            AddMissingMethod::indent_at(text, usize::from(missing.class_name_range.start()));
        let inside = match missing.last.or(missing.first_member) {
            Some(member) => AddMissingMethod::indent_at(text, usize::from(member.start())),
            None => match class_indent.contains('\t') {
                true => format!("{class_indent}\t"),
                false => format!("{class_indent}    "),
            },
        };
        let declaration = format!("{inside}{line}");

        let at = |offset: usize| TextSize::try_from(offset).ok();
        match (missing.last, missing.first_member) {
            (Some(last), _) => {
                let end = usize::from(last.end());
                if end > closes || !text.get(..end)?.ends_with(';') {
                    return None;
                }
                // A comment after the `;` belongs to the line it is on.
                let rest = text[end..closes].split('\n').next()?;
                let trimmed = rest.trim();
                let commented = trimmed.starts_with("//")
                    || (trimmed.starts_with('#') && !trimmed.starts_with("#["));
                let after = match commented {
                    true => end + rest.trim_end().len(),
                    false => end,
                };
                Some(TextEdit::insert(at(after)?, format!("\n{declaration}")))
            }
            // First in a body that holds something else, with a blank line before what follows.
            (None, Some(_)) => Some(TextEdit::insert(
                at(opens + 1)?,
                format!("\n{declaration}\n"),
            )),
            // In place of whatever separates the two braces of an empty body -- see `add_method`.
            (None, None) => {
                let after = text[..closes].rfind(|ch: char| !ch.is_whitespace())? + 1;
                Some(TextEdit::replace(
                    TextRange::new(at(after)?, at(closes)?),
                    format!("\n{declaration}\n{class_indent}"),
                ))
            }
        }
    }

    /// The declaration, without its indentation.
    fn line(text: &str, missing: &MissingConstant) -> Option<String> {
        let name = missing.name.as_str();
        match &missing.declaration {
            MissingDeclaration::Constant { visibility } => Some(format!(
                "{} const {name} = '';",
                match visibility {
                    Visibility::Public => "public",
                    Visibility::Protected => "protected",
                    Visibility::Private => "private",
                }
            )),
            MissingDeclaration::Case {
                backing: None,
                cases: _,
            } => Some(format!("case {name};")),
            MissingDeclaration::Case {
                backing: Some(backing),
                cases,
            } => {
                let written = cases
                    .iter()
                    .map(|(case, after)| {
                        let after =
                            text.get(usize::from(after.start())..usize::from(after.end()))?;
                        let value = after.trim().strip_prefix('=')?.trim();
                        let value = value.strip_suffix(';')?.trim_end();
                        Some((case.as_str(), value))
                    })
                    .collect::<Option<Vec<_>>>()?;
                let value = match backing {
                    CaseBacking::Int => Self::next_number(&written)?,
                    CaseBacking::String => Self::string_value(name, &written)?,
                };
                Some(format!("case {name} = {value};"))
            }
        }
    }

    /// One more than the highest value written, or `None` when one of them is not a number as it
    /// stands -- a constant expression, whose value this cannot tell.
    fn next_number(cases: &[(&str, &str)]) -> Option<String> {
        let mut highest: Option<i64> = None;
        for (_, written) in cases {
            let digits = written.replace('_', "").to_ascii_lowercase();
            let (sign, digits) = match digits.strip_prefix('-') {
                Some(rest) => (-1, rest),
                None => (1, digits.as_str()),
            };
            let (radix, digits) = match digits.as_bytes() {
                [b'0', b'x', ..] => (16, &digits[2..]),
                [b'0', b'b', ..] => (2, &digits[2..]),
                [b'0', b'o', ..] => (8, &digits[2..]),
                [b'0', _, ..] => (8, &digits[1..]),
                _ => (10, digits),
            };
            let value = i64::from_str_radix(digits, radix).ok()? * sign;
            highest = Some(highest.map_or(value, |highest| highest.max(value)));
        }
        match highest {
            Some(highest) => highest.checked_add(1).map(|next| next.to_string()),
            None => Some("1".to_owned()),
        }
    }

    /// The new case's string: its name spelled the way every other case's value spells its own,
    /// and in snake_case where they agree on none. `None` when a value is not a plain literal, or
    /// another case already holds the result -- two cases may not share one.
    fn string_value(name: &str, cases: &[(&str, &str)]) -> Option<String> {
        let mut values = Vec::with_capacity(cases.len());
        let mut double = !cases.is_empty();
        for (case, written) in cases {
            let quote = written
                .chars()
                .next()
                .filter(|ch| matches!(ch, '\'' | '"'))?;
            let value = written.strip_prefix(quote)?.strip_suffix(quote)?;
            if value.contains(['\\', '$', quote]) {
                return None;
            }
            double &= quote == '"';
            values.push((*case, value));
        }

        let spellings: [fn(&str) -> String; 6] = [
            str::to_owned,
            |name| Self::words(name, "_"),
            |name| Self::words(name, "-"),
            str::to_ascii_lowercase,
            str::to_ascii_uppercase,
            |name| Self::words(name, "_").to_ascii_uppercase(),
        ];
        let spelled = spellings
            .iter()
            .find(|spell| {
                !values.is_empty() && values.iter().all(|(case, value)| spell(case) == *value)
            })
            .map_or_else(|| Self::words(name, "_"), |spell| spell(name));
        if values.iter().any(|(_, value)| *value == spelled) {
            return None;
        }
        let quote = match double {
            true => '"',
            false => '\'',
        };
        Some(format!("{quote}{spelled}{quote}"))
    }

    /// `name` in lower case with `between` where a word starts: `HttpError`, `HTTPError` and
    /// `HTTP_ERROR` are all `http_error` with `_`.
    fn words(name: &str, between: &str) -> String {
        let letters: Vec<char> = name.chars().collect();
        let mut out = String::new();
        let mut pending = false;
        for (index, &letter) in letters.iter().enumerate() {
            if letter == '_' {
                pending = !out.is_empty();
                continue;
            }
            let before = index.checked_sub(1).map(|at| letters[at]);
            let starts = letter.is_uppercase()
                && before.is_some_and(|before| {
                    before.is_lowercase()
                        || before.is_ascii_digit()
                        || (before.is_uppercase()
                            && letters
                                .get(index + 1)
                                .is_some_and(|next| next.is_lowercase()))
                });
            if pending || (starts && !out.is_empty()) {
                out.push_str(between);
            }
            pending = false;
            out.extend(letter.to_lowercase());
        }
        out
    }
}
