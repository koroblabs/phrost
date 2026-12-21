//! Replacing a `@return array` that says nothing with what the body actually hands back.
//!
//! `document::WriteDocblock` writes the shape into a block that does not exist yet, and
//! `doc_tags::AddMissingDocTag` adds a `@return` that was never written -- so a declaration that
//! already carries `@return array` gets neither, and on the reference project that is most of
//! them: **866 of 2 088** declarations returning `array` or `?array` hand back a keyed literal, and
//! the ones somebody documented say the word twice over.
//!
//! # Why it is its own offer and not a case in `doc_tags`
//!
//! That module states, in its first paragraph, that nothing in it may rewrite a line already
//! written -- only the missing one is added. This *is* a rewrite, so it belongs where that rule
//! does not hold rather than as an exception inside it.
//!
//! And it is a refactor rather than a quick fix. Nothing here is wrong: `@return array` is true,
//! and a person wrote it. So there is no diagnostic behind it, nothing about it is preferred, and
//! [`Offer::unattended`] stays false -- saving a file must not rewrite what its author wrote,
//! however much better the replacement is.

use phrost_view::{Docblock, DocumentedDeclaration};

use super::{ActionKind, ActionSubject, CodeAction, Offer, SubjectSites, TextEdit, concerns};
use crate::docblock::Docblock as ParsedDocblock;

pub(super) struct RefineReturn;

impl Offer for RefineReturn {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn needs_the_project(&self) -> bool {
        true
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Declaration
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        for declaration in sites.declarations() {
            Self::refinement(sites, declaration, out);
        }
    }
}

impl RefineReturn {
    fn refinement(
        sites: &SubjectSites<'_, '_>,
        declaration: &DocumentedDeclaration,
        out: &mut Vec<CodeAction>,
    ) {
        let (view, at) = (sites.view(), sites.at());
        if !concerns(declaration.name_range, at) {
            return;
        }
        let Some(docblock) = &declaration.docblock else {
            return;
        };
        // The same three refusals `AddMissingDocTag` makes, for the same reasons: a docblock a
        // framework prints at somebody is a sentence rather than a set of tags, `{@inheritdoc}`
        // means the tags are on the declaration above, and a framework may settle documentation
        // elsewhere entirely.
        if view.user_facing_docblock(declaration.name.as_str()) {
            return;
        }
        let parsed = ParsedDocblock::parse(&docblock.text);
        if parsed.inherits() || view.documents_elsewhere(&parsed.prose) {
            return;
        }

        let Some(written) = WrittenReturn::in_docblock(docblock) else {
            return;
        };
        if !written.says_only_array() {
            return;
        }
        // What the tag *should* say, which is where the body is read -- `Documentable::returns`
        // already refines a bare `array` into the shape, so this offer is the edit and not the
        // rule.
        let Some(shape) = sites.documentable().and_then(|found| found.returns.clone()) else {
            return;
        };
        // The refinement, or the bare word back when the body settled nothing -- which is not an
        // edit worth offering.
        if written.says_only_array_as(&shape) {
            return;
        }

        let replacement = written.replacement(&shape);
        out.push(CodeAction {
            title: "Say what the returned array holds".to_owned(),
            edits: vec![TextEdit::replace(written.range(docblock), replacement)],
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}

/// The type a docblock's `@return` is written with, and where.
pub(super) struct WrittenReturn {
    /// Byte offset of the type inside the docblock's own text.
    pub(super) at: usize,
    /// Byte offset of the start of the line it is on, so the column can be worked out.
    pub(super) line_at: usize,
    /// The type as written.
    pub(super) text: String,
    /// Everything before the `*` on that line, which a wrap has to repeat.
    pub(super) prefix: String,
    /// Written on the `/**` line itself, where a shape cannot be broken over lines.
    pub(super) on_the_opener: bool,
}

impl WrittenReturn {
    /// `shape` as it should replace this tag's type: broken one field to a line where it is too
    /// long and the tag has a margin to break against.
    pub(super) fn replacement(&self, shape: &str) -> String {
        match self.on_the_opener {
            true => shape.to_owned(),
            false => super::document::written_type(&self.prefix, self.at - self.line_at, shape),
        }
    }
}

impl WrittenReturn {
    /// The one `@return` a docblock has, when it has exactly one.
    ///
    /// Read off the raw text rather than through [`crate::docblock::Tag`], because what is wanted
    /// is a *range* to replace and that parser is lexical and keeps none.
    ///
    /// Nothing is offered where a `@phpstan-return` or `@psalm-return` stands beside the plain tag.
    /// §8 records why: the prefixed one is the precise claim and the plain one is there for a
    /// reader that cannot hold it, so replacing the plain one would put two precise claims in one
    /// block, and replacing the precise one would overwrite something better than this can say.
    fn in_docblock(docblock: &Docblock) -> Option<Self> {
        Self::tag_in(docblock, "return", None)
    }

    /// The one `@param` a docblock writes for `$name`, under the same refusals as the return: a
    /// second one, or a prefixed one for the same name beside it.
    pub(super) fn param_in(docblock: &Docblock, name: &str) -> Option<Self> {
        Self::tag_in(docblock, "param", Some(name))
    }

    fn tag_in(docblock: &Docblock, tag: &str, variable: Option<&str>) -> Option<Self> {
        let text = &docblock.text;
        let mut found: Option<Self> = None;
        let mut line_at = 0usize;

        for line in text.split_inclusive('\n') {
            // A tag on the opener's own line -- `/** @param array $rows */`, the one-line block a
            // single tag is usually written as. Its prefix is no margin to wrap a shape against.
            let (content, on_the_opener) = match line.trim_start().strip_prefix("/**") {
                Some(rest) => (rest.trim_start(), true),
                None => (line.trim_start(), false),
            };
            let stars = content.len() - content.trim_start_matches('*').len();
            let body = content[stars..].trim_start();
            let name = body.strip_prefix('@').map(|rest| {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                &rest[..end]
            });
            let Some(name) = name else {
                line_at += line.len();
                continue;
            };
            let prefixed = name
                .strip_prefix("phpstan-")
                .or_else(|| name.strip_prefix("psalm-"));
            if name == tag || prefixed == Some(tag) {
                let rest = body[1 + name.len()..].trim_start();
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let names_it = variable.is_none_or(|variable| {
                    let after = rest[end..].trim_start();
                    let written = after
                        .split(char::is_whitespace)
                        .next()
                        .unwrap_or("")
                        .trim_start_matches(['&', '.']);
                    written.strip_prefix('$') == Some(variable)
                });
                if names_it {
                    // A second tag of any spelling: see the doc comment.
                    if found.is_some() || prefixed.is_some() || rest.is_empty() {
                        return None;
                    }
                    // Every step from `line` to `rest` trims from the left, so `rest` is a
                    // suffix of the line and the difference in length is where it starts.
                    let prefix_len = line.len() - content.len();
                    found = Some(Self {
                        at: line_at + (line.len() - rest.len()),
                        line_at,
                        text: rest[..end].to_owned(),
                        prefix: line[..prefix_len].to_owned(),
                        on_the_opener,
                    });
                }
            }
            line_at += line.len();
        }
        found
    }

    /// Whether the tag says the value is an array and nothing whatever about what is in it.
    ///
    /// The four spellings of that, compared case-insensitively because `NULL` is how a Drupal file
    /// writes the word everywhere else and an author is consistent before they are conventional.
    pub(super) fn says_only_array(&self) -> bool {
        matches!(
            self.text.to_ascii_lowercase().as_str(),
            "array" | "?array" | "array|null" | "null|array"
        )
    }

    /// Whether `shape` is one of the same four spellings, so replacing the tag would say nothing new.
    pub(super) fn says_only_array_as(&self, shape: &str) -> bool {
        matches!(
            shape.to_ascii_lowercase().as_str(),
            "array" | "?array" | "array|null" | "null|array"
        )
    }

    /// Where the type sits in the file.
    pub(super) fn range(&self, docblock: &Docblock) -> phrost_model::TextRange {
        let start = docblock.range.start() + phrost_model::TextSize::new(self.at as u32);
        phrost_model::TextRange::at(start, phrost_model::TextSize::new(self.text.len() as u32))
    }
}
