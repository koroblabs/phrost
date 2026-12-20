//! A Twig template written inside a PHP file: the body of a heredoc whose label says it is one.
//!
//! `protected string $template = <<<TWIG ... TWIG;` and `'#template' => <<<TWIG` are how a project
//! keeps a short template beside the code that renders it -- Drupal's `inline_template` element is
//! made for it -- and the label is the only statement of the language, as it is for every editor that
//! injects one. So the label decides and nothing else does: `TWIG`, bare or quoted.
//!
//! Every reader of a template takes the text and offsets into it, so the template is handed over as
//! the **whole file's text with everything outside the body blanked** -- same length, newlines in
//! place. An offset into the file is then the same offset into the template, and nothing above this
//! translates a position, the arrangement Blade's masking already has.

use std::{ops::Range, path::Path};

use phrost_index::RenderSite;
use phrost_model::{FileId, TextSize};

use super::{TwigCandidate, TwigMissingAttribute, TwigSymbol, variables::Typed};
use crate::{configuration::ConfigProblem, view::IndexView};

/// The label that marks a heredoc's body as a Twig template.
const LABEL: &str = "TWIG";

impl<'a> IndexView<'a> {
    /// The current file's text with only the Twig heredoc `offset` is inside left readable, if it is
    /// inside one.
    pub fn embedded_twig_at(&self, offset: TextSize) -> Option<String> {
        let file = self.current()?;
        let at = usize::from(offset);
        Self::twig_bodies(file.text(), file.hir())
            .into_iter()
            .find(|body| body.start <= at && at <= body.end)
            .map(|body| Self::masked(file.text(), body))
    }

    /// What the name at `offset` inside a Twig heredoc is, with its variables what the class keeping
    /// the template writes into the property a project named.
    pub fn embedded_twig_symbol_at(&self, offset: TextSize) -> Option<TwigSymbol> {
        let template = self.embedded_twig_at(offset)?;
        let typed = self.embedded_typed(&template, usize::from(offset));
        self.twig_symbol_in(&typed, usize::from(offset))
    }

    /// What could be written at `offset` inside a Twig heredoc, and what it would replace.
    pub fn embedded_twig_completions(
        &self,
        offset: TextSize,
        limit: usize,
    ) -> Option<(Range<usize>, Vec<TwigCandidate>)> {
        let template = self.embedded_twig_at(offset)?;
        let typed = self.embedded_typed(&template, usize::from(offset));
        self.twig_completions_in(&typed, usize::from(offset), limit)
    }

    /// What is wrong in every Twig heredoc of the current file: a name nothing declares or holds,
    /// and an attribute nothing on the object answers.
    pub fn embedded_twig_problems(&self) -> (Vec<ConfigProblem>, Vec<TwigMissingAttribute>) {
        let Some(file) = self.current() else {
            return (Vec::new(), Vec::new());
        };
        let mut problems = Vec::new();
        let mut missing = Vec::new();
        for body in Self::twig_bodies(file.text(), file.hir()) {
            let template = Self::masked(file.text(), body.clone());
            problems.extend(self.twig_problems(&template));
            if !self.skeleton.returns().twig_loaders().is_empty() {
                let typed = self.embedded_typed(&template, body.start);
                missing.extend(self.twig_missing_attributes_in(&typed, &template));
            }
        }
        (problems, missing)
    }

    /// The template `template` read with the variables of the class keeping it at `at`.
    fn embedded_typed<'v>(&'v self, template: &'v str, at: usize) -> Typed<'v, 'a> {
        // A template inside a file has no path of its own to be rendered by.
        Typed::of(self, Path::new(""), template).with_sites(self.inline_sites(at, true))
    }

    /// The files whose writes hand variables to a Twig heredoc of the current file, which have to be
    /// lowered beside it for what each variable holds to be read.
    pub fn embedded_twig_writers(&self) -> Vec<FileId> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        if self.skeleton.returns().twig_inlines().is_empty() {
            return Vec::new();
        }
        let mut files: Vec<FileId> = Self::twig_bodies(file.text(), file.hir())
            .into_iter()
            .flat_map(|body| self.inline_sites(body.start, false))
            .map(|(written_in, ..)| written_in)
            .collect();
        files.sort_unstable();
        files.dedup();
        files
    }

    /// The writes handing variables to the template a class keeps in a property, where `at` is in
    /// that property: the class's own writes and every class above it, as a project's
    /// `[[twig.inline]]` names the two properties. Only the files lowered beside this one, since a
    /// closed file keeps no body to read a value out of.
    fn inline_sites(&self, at: usize, lowered: bool) -> Vec<(FileId, &'a RenderSite, Box<str>)> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        let inlines = self.skeleton.returns().twig_inlines();
        let offset = TextSize::try_from(at).unwrap_or_default();
        if inlines.is_empty() {
            return Vec::new();
        }
        let Some(class) = self.enclosing_class(offset) else {
            return Vec::new();
        };
        let hir = file.hir();
        let Some(property) = hir.classes().find_map(|(_, data)| {
            hir.member_list(data.members).iter().find_map(|&member| {
                let member = hir.member(member);
                (member.kind == phrost_hir::MemberKind::Property
                    && member.full_range.contains(offset))
                .then_some(member.name.as_str())
            })
        }) else {
            return Vec::new();
        };
        let is_or_below = |below: &str, above: &str| {
            below.eq_ignore_ascii_case(above)
                || self.descends_from(below, above, crate::resolve::HIERARCHY_DEPTH)
        };
        let mut sites = Vec::new();
        let skeleton: &'a phrost_index::ProjectSkeleton = self.skeleton;
        for inline in inlines {
            if *inline.template != *property.trim_start_matches('$')
                || !is_or_below(class.as_str(), &inline.class)
            {
                continue;
            }
            for (written_in, site) in skeleton.renderers_of(&inline.filed_as()) {
                if site
                    .class
                    .as_ref()
                    .is_some_and(|writer| is_or_below(class.as_str(), writer.as_str()))
                    && (!lowered || self.open.contains(written_in))
                {
                    sites.push((written_in, site, Box::default()));
                }
            }
        }
        sites
    }

    /// The current file's text once per Twig heredoc in it, each with only that one readable.
    pub fn embedded_twigs(&self) -> Vec<String> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        Self::twig_bodies(file.text(), file.hir())
            .into_iter()
            .map(|body| Self::masked(file.text(), body))
            .collect()
    }

    /// Where the body of every heredoc labelled [`LABEL`] is: from the line after `<<<TWIG` to the
    /// start of the line closing it.
    ///
    /// Read off the text, and only where the lexer says the body is a string -- so `<<<TWIG` in a
    /// comment or inside another string is nothing.
    fn twig_bodies(text: &str, hir: &phrost_hir::FileHir) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut from = 0;
        while let Some(at) = text[from..].find("<<<").map(|at| from + at) {
            from = at + 3;
            let line_end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            let label = text[at + 3..line_end]
                .trim()
                .trim_matches(|quote| quote == '\'' || quote == '"');
            if label != LABEL || line_end == text.len() {
                continue;
            }
            // Code, not a comment or a string mentioning one: everything after a false opener up
            // to the next closing line would otherwise be read as a template.
            let opener = TextSize::try_from(at).unwrap_or_default();
            if hir.inside_string(opener)
                || hir
                    .comment_ranges()
                    .iter()
                    .any(|comment| comment.contains(opener))
            {
                continue;
            }
            let start = line_end + 1;
            // The first line after it whose text, indentation aside, begins with the label and goes
            // on with no more of a name -- PHP 7.3's closing rule.
            let mut line = start;
            let mut end = None;
            while line < text.len() {
                let next = text[line..]
                    .find('\n')
                    .map_or(text.len(), |end| line + end + 1);
                let written = text[line..next].trim_start();
                if let Some(rest) = written.strip_prefix(LABEL)
                    && !rest
                        .chars()
                        .next()
                        .is_some_and(|after| after.is_ascii_alphanumeric() || after == '_')
                {
                    end = Some(line);
                    break;
                }
                line = next;
            }
            let Some(end) = end else {
                continue;
            };
            // The lexer's parts of a heredoc begin past the indentation the closing line takes off,
            // so the question is whether one lies in the body, not whether one begins where it does.
            let lexed = hir
                .string_literals()
                .any(|part| usize::from(part.start()) >= start && usize::from(part.start()) < end);
            if start < end && lexed {
                found.push(start..end);
            }
            from = end;
        }
        found
    }

    /// `text` with every byte outside `body` a space, newlines kept.
    ///
    /// Byte for byte, so a character outside the body written in several bytes becomes as many
    /// spaces; the body begins and ends at a line's start, so what it keeps is whole characters.
    fn masked(text: &str, body: Range<usize>) -> String {
        let bytes = text
            .bytes()
            .enumerate()
            .map(|(at, byte)| match (body.contains(&at), byte) {
                (true, _) => byte,
                (false, b'\n') => b'\n',
                (false, _) => b' ',
            })
            .collect::<Vec<u8>>();
        String::from_utf8(bytes).unwrap_or_default()
    }
}
