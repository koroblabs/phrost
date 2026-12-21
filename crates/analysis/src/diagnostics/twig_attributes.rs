//! What is wrong in a Twig template beyond the names it loads and calls: an attribute nothing on the
//! object answers. The judgement is the view's -- see `IndexView::twig_missing_attributes` -- and this
//! only words it.

use phrost_view::IndexView;

use super::{CheckEntry, Diagnostic, Reads, Severity};

pub(crate) const UNDEFINED_ATTRIBUTE: &str = "undefined-attribute";

/// Not a [`Check`](super::Check): a `.twig` file is not PHP, and arrives through
/// [`config_diagnostics`](super::config_diagnostics) with its text.
pub(super) const ENTRY: CheckEntry = CheckEntry {
    codes: &[UNDEFINED_ATTRIBUTE],
    about: "A Twig attribute such as `{{ invoice.totl }}` that no property or getter on the \
            object's class answers.",
    asked_for: None,
    reads: Reads::Templates,
};

/// `{{ invoice.totl }}` on a class with no `totl` property and no `totl()`, `getTotl()`, `isTotl()`
/// or `hasTotl()`. A warning and not an error: without `strict_variables` Twig renders nothing there
/// rather than throwing, which is wrong and is not a crash.
pub(super) fn missing_attributes(
    view: &IndexView<'_>,
    path: &std::path::Path,
    text: &str,
) -> Vec<Diagnostic> {
    worded(view.twig_missing_attributes(path, text))
}

/// Each attribute nothing answers, as the warning that says so.
pub(super) fn worded(missing: Vec<phrost_view::twig::TwigMissingAttribute>) -> Vec<Diagnostic> {
    missing
        .into_iter()
        .filter_map(|missing| {
            let class = phrost_view::display_class_name(missing.class.as_str());
            let name = &missing.name;
            let getters = {
                let mut chars = name.chars();
                let capitalised = chars
                    .next()
                    .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                    .unwrap_or_default();
                format!("{name}(), get{capitalised}(), is{capitalised}() or has{capitalised}()")
            };
            let message = match missing.called {
                true => format!("{class} has no method {getters}"),
                false => format!("{class} has no property ${name} and no method {getters}"),
            };
            Some(Diagnostic {
                range: phrost_model::TextRange::new(
                    phrost_model::TextSize::try_from(missing.range.start).ok()?,
                    phrost_model::TextSize::try_from(missing.range.end).ok()?,
                ),
                severity: Severity::Warning,
                code: UNDEFINED_ATTRIBUTE,
                message,
                unnecessary: false,
                deprecated: false,
            })
        })
        .collect()
}
