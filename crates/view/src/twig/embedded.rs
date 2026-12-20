//! A Twig template written inside a PHP file: the body of a heredoc whose label says it is one, or
//! the string a framework's inline element renders.
//!
//! `protected string $template = <<<TWIG ... TWIG;` and `'#template' => <<<TWIG` are how a project
//! keeps a short template beside the code that renders it, and the label is the only statement of
//! the language, as it is for every editor that injects one: `TWIG`, bare or quoted. The other
//! statement is the element itself -- Drupal's `['#type' => 'inline_template', '#template' => '...',
//! '#context' => [...]]` says the string is a template and the literal beside it its variables, in
//! whatever quotes it is written.
//!
//! Every reader of a template takes the text and offsets into it, so the template is handed over as
//! the **whole file's text with everything outside the body blanked** -- same length, newlines in
//! place. An offset into the file is then the same offset into the template, and nothing above this
//! translates a position, the arrangement Blade's masking already has.

use std::{borrow::Cow, ops::Range, path::Path};

use phrost_hir::{
    FileHir,
    body::{ArrayElementKind, ExprData, LiteralKind},
};
use phrost_index::{RenderKind, RenderSite};
use phrost_model::{FileId, TextRange, TextSize};

use super::{TwigCandidate, TwigMissingAttribute, TwigSymbol, variables::Typed};
use crate::{configuration::ConfigProblem, view::IndexView};

/// The label that marks a heredoc's body as a Twig template.
const LABEL: &str = "TWIG";

/// A template written in the file: where its body is, and the variables the element rendering it
/// hands over beside it, when an inline element does.
struct Embedded {
    body: Range<usize>,
    context: Option<RenderSite>,
}

impl<'a> IndexView<'a> {
    /// The current file's text with only the Twig heredoc `offset` is inside left readable, if it is
    /// inside one.
    pub fn embedded_twig_at(&self, offset: TextSize) -> Option<String> {
        let file = self.current()?;
        let found = self.embedded_at(offset)?;
        Some(Self::masked(file.text(), found.body))
    }

    /// The template written in the current file that `offset` is inside.
    fn embedded_at(&self, offset: TextSize) -> Option<Embedded> {
        // Asked on every hover and goto: a position outside every string is in no template, and
        // saying so costs no walk.
        if !self.current()?.hir().inside_string(offset) {
            return None;
        }
        let at = usize::from(offset);
        self.embedded()
            .into_iter()
            .find(|found| found.body.start <= at && at <= found.body.end)
    }

    /// What the name at `offset` inside a Twig heredoc is, with its variables what the class keeping
    /// the template writes into the property a project named.
    pub fn embedded_twig_symbol_at(&self, offset: TextSize) -> Option<TwigSymbol> {
        let found = self.embedded_at(offset)?;
        let template = Self::masked(self.current()?.text(), found.body.clone());
        let typed = self.embedded_typed(&template, found);
        self.twig_symbol_in(&typed, usize::from(offset))
    }

    /// What could be written at `offset` inside a Twig heredoc, and what it would replace.
    pub fn embedded_twig_completions(
        &self,
        offset: TextSize,
        limit: usize,
    ) -> Option<(Range<usize>, Vec<TwigCandidate>)> {
        let found = self.embedded_at(offset)?;
        let template = Self::masked(self.current()?.text(), found.body.clone());
        let typed = self.embedded_typed(&template, found);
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
        for found in self.embedded() {
            let template = Self::masked(file.text(), found.body.clone());
            problems.extend(self.twig_problems(&template));
            if !self.skeleton.returns().twig_loaders().is_empty() {
                let typed = self.embedded_typed(&template, found);
                missing.extend(self.twig_missing_attributes_in(&typed, &template));
            }
        }
        (problems, missing)
    }

    /// The template `template` read with the variables handed over where it is written: the
    /// element's context beside it, and the writes of the class keeping it.
    fn embedded_typed<'v>(&'v self, template: &'v str, found: Embedded) -> Typed<'v, 'a> {
        let mut sites: Vec<(FileId, Cow<'a, RenderSite>, Box<str>)> = self
            .inline_sites(found.body.start, true)
            .into_iter()
            .map(|(file, site, prefix)| (file, Cow::Borrowed(site), prefix))
            .collect();
        if let (Some(context), Some(file)) = (found.context, self.current_file_id()) {
            sites.push((file, Cow::Owned(context), Box::default()));
        }
        // A template inside a file has no path of its own to be rendered by.
        Typed::of(self, Path::new(""), template).with_sites(sites)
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

    /// Every token inside the tags of every template written in the current file, painted, in file
    /// offsets. The markup around the tags is the host's to colour, as a string holding markup is.
    pub fn embedded_twig_paint(&self) -> Vec<(TextRange, phrost_twig::paint::PaintKind)> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        let text = file.text();
        let mut painted = Vec::new();
        for found in self.embedded() {
            let Some(body) = text.get(found.body.clone()) else {
                continue;
            };
            for token in phrost_twig::paint::paint(body) {
                let (Ok(start), Ok(end)) = (
                    TextSize::try_from(found.body.start + token.range.start),
                    TextSize::try_from(found.body.start + token.range.end),
                ) else {
                    continue;
                };
                painted.push((TextRange::new(start, end), token.kind));
            }
        }
        painted
    }

    /// The current file's text once per Twig heredoc in it, each with only that one readable.
    pub fn embedded_twigs(&self) -> Vec<String> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        self.embedded()
            .into_iter()
            .map(|found| Self::masked(file.text(), found.body))
            .collect()
    }

    /// Every template written in the current file, in the order the bodies begin.
    fn embedded(&self) -> Vec<Embedded> {
        let Some(file) = self.current() else {
            return Vec::new();
        };
        let (text, hir) = (file.text(), file.hir());
        let mut found: Vec<Embedded> = Self::twig_bodies(text, hir)
            .into_iter()
            .map(|body| Embedded {
                body,
                context: None,
            })
            .collect();
        for rule in self.skeleton.returns().render_arrays() {
            let Some(element) = &rule.inline else {
                continue;
            };
            // Most files name no inline element, and the walk over every expression is the cost.
            if !text.contains(&*element.type_value) {
                continue;
            }
            for (_, expr) in hir.expressions() {
                let ExprData::ArrayLiteral { elements, .. } = expr else {
                    continue;
                };
                let Some((template, context)) =
                    Self::inline_element(text, hir, element, hir.expr_list(*elements))
                else {
                    continue;
                };
                for literal in Self::template_literals(hir, template) {
                    // A heredoc labelled as a template is one already; the element only adds its
                    // variables. Any other string literal is one because the element renders it.
                    if let Some(heredoc) = found.iter_mut().find(|known| {
                        literal.start() <= TextSize::try_from(known.body.start).unwrap_or_default()
                            && TextSize::try_from(known.body.end).unwrap_or_default()
                                <= literal.end()
                    }) {
                        heredoc.context = context.clone();
                    } else if let Some(body) = Self::quoted_body(text, hir, literal)
                        && !found.iter().any(|known| known.body == body)
                    {
                        found.push(Embedded {
                            body,
                            context: context.clone(),
                        });
                    }
                }
            }
        }
        found.sort_by_key(|known| known.body.start);
        found
    }

    /// The template's value and the context literal beside it, when `elements` are an inline
    /// element's: its type key naming it, and a template key.
    fn inline_element(
        text: &str,
        hir: &FileHir,
        element: &phrost_index::InlineElement,
        entries: &[phrost_hir::ExprId],
    ) -> Option<(phrost_hir::ExprId, Option<RenderSite>)> {
        let mut named = false;
        let mut template = None;
        let mut context = None;
        for &entry in entries {
            let ExprData::ArrayElement {
                kind: ArrayElementKind::LiteralKey { name, .. },
                value,
                ..
            } = hir.expr(entry)
            else {
                continue;
            };
            let value_data = hir.expr(*value);
            match name.as_str() {
                key if key == &*element.type_key => {
                    named = matches!(value_data, ExprData::Literal { kind: LiteralKind::String, range, .. }
                        if Self::unquoted_literal(text, *range) == Some(&*element.type_value));
                }
                key if key == &*element.template_key => template = Some(*value),
                key if key == &*element.context_key => {
                    if let ExprData::ArrayLiteral { elements, range } = value_data {
                        let keys = hir
                            .expr_list(*elements)
                            .iter()
                            .filter_map(|&entry| match hir.expr(entry) {
                                ExprData::ArrayElement {
                                    kind: ArrayElementKind::LiteralKey { name, .. },
                                    ..
                                } => Some(name.as_str().into()),
                                _ => None,
                            })
                            .collect::<Box<[Box<str>]>>();
                        context = Some(RenderSite {
                            template: Box::default(),
                            data: range.start(),
                            keys,
                            kind: RenderKind::Array,
                            class: None,
                            inherits: false,
                        });
                    }
                }
                _ => {}
            }
        }
        named.then_some((template?, context))
    }

    /// The string literals a template's value is written as, in this file: the literal itself, what
    /// a local is assigned in the body it is read in, a property's default, and what a method of the
    /// class returns. Each is the template's text, since the element renders whichever one it is.
    fn template_literals(hir: &FileHir, value: phrost_hir::ExprId) -> Vec<phrost_model::TextRange> {
        let literal = |expr: phrost_hir::ExprId| match hir.expr(expr) {
            ExprData::Literal {
                kind: LiteralKind::String,
                range,
                ..
            } => Some(*range),
            _ => None,
        };
        match hir.expr(value) {
            ExprData::Variable { name, range } => {
                let Some(body) = phrost_index::enclosing_body(hir, range.start()) else {
                    return Vec::new();
                };
                hir.expressions()
                    .filter_map(|(_, expr)| match expr {
                        ExprData::Assign {
                            operator: phrost_hir::body::AssignOp::Plain,
                            target,
                            value,
                            ..
                        } => match hir.expr(*target) {
                            ExprData::Variable {
                                name: assigned,
                                range,
                            } if assigned == name && body.contains_range(*range) => literal(*value),
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect()
            }
            ExprData::PropertyAccess {
                receiver,
                name: Some(property),
                range,
                ..
            } if Self::is_this(hir, *receiver) => {
                let Some(member) = Self::own_member(hir, range.start(), property.as_str()) else {
                    return Vec::new();
                };
                // The default is the one string the declaration writes after its name.
                hir.string_literals()
                    .find(|written| {
                        written.start() >= member.name_range.end()
                            && member.full_range.contains_range(*written)
                    })
                    .into_iter()
                    .collect()
            }
            ExprData::MethodCall {
                receiver,
                name: Some(method),
                range,
                ..
            } if Self::is_this(hir, *receiver) => {
                let Some(body) = Self::own_member(hir, range.start(), method.as_str())
                    .and_then(|member| member.body)
                else {
                    return Vec::new();
                };
                hir.stmt_list(hir.body(body).statements)
                    .iter()
                    .filter_map(|&statement| match hir.stmt(statement) {
                        phrost_hir::body::StmtData::Return {
                            value: Some(value), ..
                        } => literal(*value),
                        _ => None,
                    })
                    .collect()
            }
            // The value itself: a quoted string, or a heredoc the label already made a template.
            written => vec![written.range()],
        }
    }

    /// Whether `expr` is `$this`.
    fn is_this(hir: &FileHir, expr: phrost_hir::ExprId) -> bool {
        matches!(hir.expr(expr), ExprData::Variable { name, .. } if name.as_str() == "this")
    }

    /// The member named `name` of the class whose body `at` is in, declared in this file -- a
    /// property by its name with or without the `$`.
    fn own_member<'h>(
        hir: &'h FileHir,
        at: TextSize,
        name: &str,
    ) -> Option<&'h phrost_hir::MemberData> {
        let (_, class) = hir
            .classes()
            .filter(|(_, class)| class.body_range.contains(at))
            .min_by_key(|(_, class)| class.body_range.len())?;
        hir.member_list(class.members)
            .iter()
            .map(|&member| hir.member(member))
            .find(|member| member.name.as_str().trim_start_matches('$') == name)
    }

    /// The text between the quotes of a string literal at `range`, when that text is the string's
    /// value: no escape, and in double quotes no interpolation. A template written with either is
    /// one Twig reads differently from the source, and offsets into it would not be the file's.
    fn quoted_body(
        text: &str,
        hir: &FileHir,
        range: phrost_model::TextRange,
    ) -> Option<Range<usize>> {
        // One literal, not an expression beginning and ending with one: `'a' . $b . 'c'`.
        if hir.string_at(range.start()) != Some(range) {
            return None;
        }
        let written = text.get(usize::from(range.start())..usize::from(range.end()))?;
        let quote = written.chars().next()?;
        let inner = written
            .strip_prefix(quote)?
            .strip_suffix(quote)
            .filter(|_| quote == '\'' || quote == '"')?;
        if inner.contains('\\') || (quote == '"' && inner.contains('$')) {
            return None;
        }
        let start = usize::from(range.start()) + 1;
        Some(start..start + inner.len())
    }

    /// A string literal's text without its quotes.
    fn unquoted_literal(text: &str, range: phrost_model::TextRange) -> Option<&str> {
        let written = text.get(usize::from(range.start())..usize::from(range.end()))?;
        written.strip_prefix(['\'', '"'])?.strip_suffix(['\'', '"'])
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
