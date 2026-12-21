//! Statements a `try` could be put around, and what its `catch` would be for.

use phrost_model::{Name, TextRange, TextSize};

use crate::{detached_code::Code, resolve::HIERARCHY_DEPTH, view::IndexView};

/// The code a `try` goes around.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Guarded {
    /// From the first line's first character to the last one's last, comments beside it included.
    pub range: TextRange,
    /// The same code, one level further in, without the first line's indentation.
    pub code: String,
    /// How far in the code stands now.
    pub indent: String,
    pub step: String,
    /// What it can throw, as far as anything says. A class whose parent is here is left out.
    pub throws: Vec<Name>,
    /// What to call the exception, without the `$`.
    pub variable: &'static str,
}

impl IndexView<'_> {
    /// What a `try` would go around at `at`: the selected statements, or the one a cursor is in
    /// when the call under it declares an exception nothing around catches.
    pub fn guarded_at(&self, at: TextRange) -> Option<Guarded> {
        if self.is_template() {
            return None;
        }
        let open = self.current()?;
        let (hir, text) = (open.hir(), open.text());
        let code = Code { hir, text };
        let selected = match at.is_empty() {
            true => at,
            false => {
                let written = code.slice(at);
                let start = usize::from(at.start()) + written.len() - written.trim_start().len();
                let end = usize::from(at.start()) + written.trim_end().len();
                (start < end).then(|| {
                    Some(TextRange::new(
                        TextSize::try_from(start).ok()?,
                        TextSize::try_from(end).ok()?,
                    ))
                })??
            }
        };
        let found = phrost_body::wrappable_at(hir, selected)?;
        if selected.is_empty() && !self.a_call_here_throws(hir, found.body, selected) {
            return None;
        }
        let commented = match selected.is_empty() {
            true => found.range,
            false => code.with_comments(selected, found.range)?,
        };
        let range = code.whole_lines(commented)?;
        // Both have to be the first statement of a file.
        let opens_the_file = ["declare", "namespace"]
            .iter()
            .any(|word| code.holds_word(range, word));
        if opens_the_file || code.slice(range).contains("?>") {
            return None;
        }

        let thrown = self.thrown_out_of(hir, found.body, found.range);
        let throws = thrown
            .iter()
            .filter(|class| {
                !thrown.iter().any(|other| {
                    other != *class
                        && self.descends_from(class.as_str(), other.as_str(), HIERARCHY_DEPTH)
                })
            })
            .cloned()
            .collect();
        // Caught twice under one name, the outer exception would be gone after the inner handler.
        let taken = found.caught_as.iter().any(|name| name.as_str() == "e")
            || self
                .local_occurrences(found.range.start(), "e")
                .iter()
                .any(|occurrence| found.range.contains_range(occurrence.range));
        let indent = self.indentation_at(range.start());
        let step = self.indent_step().unwrap_or_else(|| "    ".to_owned());
        Some(Guarded {
            range,
            code: code.at_depth(range, &indent, &format!("{indent}{step}")),
            indent,
            step,
            throws,
            variable: match taken {
                true => "exception",
                false => "e",
            },
        })
    }

    /// One level of indentation as this file writes it: how far in the first body that has a line
    /// of its own stands from its declaration.
    pub(crate) fn indent_step(&self) -> Option<String> {
        let hir = self.current()?.hir();
        let methods = hir.classes().flat_map(|(_, class)| {
            hir.member_list(class.members)
                .iter()
                .map(|&id| (hir.member(id).full_range, hir.member(id).body))
        });
        let functions = hir
            .functions()
            .map(|(_, function)| (function.full_range, function.body));
        methods.chain(functions).find_map(|(declared, body)| {
            let &first = hir.stmt_list(hir.body(body?).statements).first()?;
            let inside = self.indentation_at(hir.stmt(first).range().start());
            inside
                .strip_prefix(&self.indentation_at(declared.start()))
                .filter(|step| !step.is_empty())
                .map(str::to_owned)
        })
    }
}
