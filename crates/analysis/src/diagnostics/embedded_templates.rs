//! What is wrong in a Twig template written inside a PHP file: the body of a `<<<TWIG` heredoc.
//!
//! The same findings a template file gets -- a filter, function or test nothing declares, a template
//! name nothing holds, an attribute nothing on the object answers -- under the same codes, so a
//! project that switched one off has switched it off here too. Each heredoc is read on its own, as
//! the template Twig compiles it into.

use phrost_view::IndexView;

use super::{Check, Diagnostic, catalog, twig_attributes};

pub(super) struct EmbeddedTemplates;

impl Check for EmbeddedTemplates {
    fn run(&self, view: &IndexView<'_>, out: &mut Vec<Diagnostic>) {
        let (problems, missing) = view.embedded_twig_problems();
        for problem in problems {
            let Some(mut found) = catalog::reported(&problem.used) else {
                continue;
            };
            let (Ok(start), Ok(end)) = (
                phrost_model::TextSize::try_from(problem.range.start),
                phrost_model::TextSize::try_from(problem.range.end),
            ) else {
                continue;
            };
            found.range = phrost_model::TextRange::new(start, end);
            out.push(found);
        }
        out.extend(twig_attributes::worded(missing));
    }

    fn codes(&self) -> &'static [&'static str] {
        &[
            catalog::UNKNOWN_CATALOG_KEY,
            twig_attributes::UNDEFINED_ATTRIBUTE,
        ]
    }

    fn about(&self) -> &'static str {
        "A Twig template inside a `<<<TWIG` heredoc that names a key nothing \
            registers, or an attribute the object it is read from does not have."
    }
}
