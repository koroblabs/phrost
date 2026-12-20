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

use std::ops::Range;

use phrost_model::TextSize;

use crate::view::IndexView;

/// The label that marks a heredoc's body as a Twig template.
const LABEL: &str = "TWIG";

impl IndexView<'_> {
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
