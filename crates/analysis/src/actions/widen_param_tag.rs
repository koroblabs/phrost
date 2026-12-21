//! Letting a `@param` take what its callers pass, where only the tag refuses it.
//!
//! `optionLabel(array $options, ...)` documented `@param array<string, string> $options` and
//! handed `['1' => '1 Recent']`, whose key PHP makes an `int`: the hint takes the array and the
//! code works, and the tag says something narrower than the code does. Two fixes are honest --
//! change what is passed, or change what the tag claims -- and only the second is an edit the index
//! can write, because what the first should be is the author's design.
//!
//! So this is offered only where the tag is the *whole* of the refusal: the native hint, or the
//! absence of one, takes the value (`IncompatibleArgument::widen_tag_of`). Widening a hint would
//! change what PHP lets in, which is a different change from making a comment true.
//!
//! A quick fix and never preferred: it changes a contract other callers read, and whether the
//! contract or the caller is the wrong one is a person's call. For the same reason it is not
//! [`Offer::unattended`].
//!
//! The callee may be declared in another file of the project, and usually is. Its docblock is
//! found by the range the index keeps for it and read from that file's text, which the request
//! supplies ([`super::ActionRequest::other_files`]) -- and the text there has to still be a
//! docblock, or nothing is offered: an index a moment behind an edit must not aim a rewrite at
//! whatever now stands at those bytes.

use phrost_model::{TextRange, TextSize};
use phrost_view::Docblock;

use super::{
    ActionKind, ActionSubject, CodeAction, FileEdits, Offer, OtherFile, SubjectSites, TextEdit,
    concerns,
};
use crate::diagnostics::arguments::INCOMPATIBLE_ARGUMENT;

pub(super) struct WidenParamTag;

impl Offer for WidenParamTag {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let (view, at) = (sites.view(), sites.at());
        let found: Vec<_> = view
            .incompatible_arguments_at(at)
            .into_iter()
            .filter(|found| found.widen_tag_of.is_some() && concerns(found.range, at))
            .collect();
        if found.is_empty() {
            return;
        }
        for argument in found {
            let Some(callee) = &argument.widen_tag_of else {
                continue;
            };
            let Some(docblock) = Self::docblock_of(sites, callee) else {
                continue;
            };
            let Some(tag) = WrittenParam::in_docblock(&docblock, argument.parameter.as_str())
            else {
                continue;
            };
            let Some(refused) = argument.widen_with.as_deref() else {
                continue;
            };
            let Some(widened) = Widened::of(&tag.text, refused) else {
                continue;
            };
            let edit = TextEdit::replace(tag.range(&docblock), widened.clone());
            let here = Some(callee.file) == view.current_file_id();
            out.push(CodeAction {
                title: format!("Let @param ${} take {widened}", argument.parameter),
                edits: match here {
                    true => vec![edit.clone()],
                    false => Vec::new(),
                },
                preferred: false,
                kind: ActionKind::QuickFix,
                fixes: Some(INCOMPATIBLE_ARGUMENT),
                elsewhere: match here {
                    true => Vec::new(),
                    false => vec![FileEdits {
                        file: OtherFile::Indexed(callee.file),
                        edits: vec![edit],
                    }],
                },
                creates: None,
            });
        }
    }
}

impl WidenParamTag {
    /// The callee's docblock as its file holds it now, or `None` when that text cannot be had or
    /// is no longer a docblock.
    fn docblock_of(
        sites: &SubjectSites<'_, '_>,
        callee: &phrost_view::SymbolLocation,
    ) -> Option<Docblock> {
        let range = callee.docblock_range?;
        let view = sites.view();
        let text: String = match Some(callee.file) == view.current_file_id() {
            true => view.text_in(range)?.to_owned(),
            false => {
                let whole = (sites.other_files()?.0)(&OtherFile::Indexed(callee.file))?;
                whole
                    .get(usize::from(range.start())..usize::from(range.end()))?
                    .to_owned()
            }
        };
        (text.starts_with("/**") && text.ends_with("*/")).then(|| Docblock {
            text: text.into(),
            range,
        })
    }
}

/// The type a docblock's `@param` for one parameter is written with, and where.
struct WrittenParam {
    /// Byte offset of the type inside the docblock's own text.
    at: usize,
    /// The type as written.
    text: String,
}

impl WrittenParam {
    /// The one `@param` naming `name`, when there is exactly one and no prefixed tag beside it.
    ///
    /// A `@phpstan-param` or `@psalm-param` for the same name is the claim the checks read, and
    /// widening the plain one beside it would change nothing they say -- so nothing is offered.
    fn in_docblock(docblock: &Docblock, name: &str) -> Option<Self> {
        let text = &docblock.text;
        let mut found = None;
        let mut line_at = 0usize;
        for line in text.split_inclusive('\n') {
            let content = line.trim_start();
            let stars = content.len() - content.trim_start_matches('*').len();
            let body = content[stars..].trim_start();
            let tag_end = body.find(char::is_whitespace).unwrap_or(body.len());
            let tag = &body[..tag_end];
            if matches!(tag, "@param" | "@phpstan-param" | "@psalm-param")
                && let Some((offset, written)) = Self::typed(&body[tag_end..], name)
            {
                if tag != "@param" || found.is_some() {
                    return None;
                }
                let body_at = line_at + (line.len() - body.len());
                found = Some(Self {
                    at: body_at + tag_end + offset,
                    text: written.to_owned(),
                });
            }
            line_at += line.len();
        }
        found
    }

    /// In what follows a tag, the type written before `$name` and where it starts, when the tag is
    /// about `name`. The type may hold spaces -- `array<string, string>` -- so it runs up to the
    /// variable rather than to the first blank.
    fn typed<'t>(rest: &'t str, name: &str) -> Option<(usize, &'t str)> {
        let variable = format!("${name}");
        let mut from = 0;
        let found = loop {
            let at = from + rest[from..].find(&variable)?;
            let after = rest[at + variable.len()..].chars().next();
            if !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                break at;
            }
            from = at + variable.len();
        };
        let before = rest[..found].trim_end_matches(['&', '.']).trim_end();
        let start = before.len() - before.trim_start().len();
        let written = before.trim_start();
        (!written.is_empty()).then_some((start, written))
    }

    fn range(&self, docblock: &Docblock) -> TextRange {
        TextRange::at(
            docblock.range.start() + TextSize::new(self.at as u32),
            TextSize::new(self.text.len() as u32),
        )
    }
}

/// A written type made to take one more.
struct Widened;

impl Widened {
    /// `written` taking `refused` as well, in the shortest spelling that says so, or `None` when
    /// it already names it.
    ///
    /// Two arrays of one value type become one array keyed by either: `array<string, string>`
    /// taking `array<int, string>` is `array<int|string, string>`, which is what a person writes
    /// and what PHP's own keys are. Anything else is a union, with a leading `?` spelled out so the
    /// result stays a type a docblock can hold.
    fn of(written: &str, refused: &str) -> Option<String> {
        if let (Some((k1, v1)), Some((k2, v2))) = (Self::keyed(written), Self::keyed(refused))
            && Self::same(v1, v2)
        {
            let mut keys = Self::operands(k1);
            for key in Self::operands(k2) {
                if !keys.iter().any(|kept| Self::same(kept, key)) {
                    keys.push(key);
                }
            }
            keys.sort_unstable();
            let widened = format!("array<{}, {}>", keys.join("|"), v1.trim());
            return (!Self::same(&widened, written)).then_some(widened);
        }
        let written = match written.strip_prefix('?') {
            Some(rest) => format!("{rest}|null"),
            None => written.to_owned(),
        };
        let mut operands: Vec<String> = Self::operands(&written)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let before = operands.len();
        for operand in Self::operands(refused) {
            if !operands.iter().any(|kept| Self::same(kept, operand)) {
                operands.push(operand.to_owned());
            }
        }
        if operands.len() == before {
            return None;
        }
        // `null` last, where a person writes it.
        operands.sort_by_key(|operand| operand.eq_ignore_ascii_case("null"));
        Some(operands.join("|"))
    }

    /// The key and value of an `array<K, V>`.
    fn keyed(text: &str) -> Option<(&str, &str)> {
        let inner = text.trim().strip_prefix("array<")?.strip_suffix('>')?;
        let parts = Self::split_top(inner, ',');
        match parts.as_slice() {
            [key, value] => Some((key.trim(), value.trim())),
            _ => None,
        }
    }

    /// The operands of a union, at the top level only.
    fn operands(text: &str) -> Vec<&str> {
        Self::split_top(text, '|')
            .into_iter()
            .map(str::trim)
            .filter(|operand| !operand.is_empty())
            .collect()
    }

    fn split_top(text: &str, separator: char) -> Vec<&str> {
        let mut parts = Vec::new();
        let (mut depth, mut start) = (0i32, 0usize);
        for (at, c) in text.char_indices() {
            match c {
                '<' | '{' | '(' | '[' => depth += 1,
                '>' | '}' | ')' | ']' => depth -= 1,
                c if c == separator && depth == 0 => {
                    parts.push(&text[start..at]);
                    start = at + c.len_utf8();
                }
                _ => {}
            }
        }
        parts.push(&text[start..]);
        parts
    }

    /// Whether two spellings are one type but for blanks and case.
    fn same(a: &str, b: &str) -> bool {
        let squeeze = |text: &str| {
            text.chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        squeeze(a) == squeeze(b)
    }
}
