//! Every rule the linter has, as a person deciding what to switch on reads about it.
//!
//! Asked of mago's own registry rather than listed here: a list would go stale at the next mago
//! version, and `docs/checks.md` is rendered from this, so a stale list would be a reference that
//! lies. What phrost decides on top -- which categories run unasked, which rules it holds back,
//! which findings it narrows -- is read from the same constants `lint` itself goes by.

use mago_allocator::LocalArena;
use mago_linter::{
    Linter, integration::IntegrationSet, requirements::RuleRequirements, settings::Settings,
};

use super::{LintCategory, LintSelection, PREFERENCE_IN_A_FACTUAL_CATEGORY, php_floor::PhpFloor};

/// One rule.
#[derive(Clone, Debug)]
pub struct LintRuleEntry {
    pub code: &'static str,
    pub category: LintCategory,
    /// The first paragraph of mago's description, on one line.
    pub about: String,
    /// Whether mago runs the rule unless told not to. A rule mago keeps off runs only when a
    /// project names it in `on`.
    pub on_in_mago: bool,
    /// The integrations the rule needs, any one of them, by mago's name for each. phrost turns an
    /// integration on for the framework it finds in the project.
    pub needs: Vec<String>,
    /// Whether a project with no `phrost.toml` sees it, given the integrations it needs.
    pub unasked: bool,
    /// Whether phrost keeps it off by default even though its category runs: see
    /// `PREFERENCE_IN_A_FACTUAL_CATEGORY`.
    pub held_back: bool,
    /// What phrost leaves out of the rule's findings, when it leaves anything out.
    pub narrowed: Option<&'static str>,
}

/// The rules whose findings `lint` filters, and what each filter drops. A new filter in `lint`
/// adds its line here, or the reference says the rule reports something it does not.
const NARROWED: &[(&str, &str)] = &[
    (
        "no-literal-password",
        "A value that cannot be a credential: a message, a type name, a route, a placeholder, an \
         entity tag or a password hash.",
    ),
    (
        "no-insecure-comparison",
        "A comparison against a string written in the source, and one of a `foreach` variable \
         against another bare local.",
    ),
    (
        "no-error-control-operator",
        "`@trigger_error(..., E_USER_DEPRECATED)`, the way a library is asked to raise a \
         deprecation.",
    ),
    (
        "no-empty-catch-clause",
        "A `catch` whose block holds a comment saying why it is empty.",
    ),
];

/// Every rule mago has, sorted by category and then by code.
pub fn catalogue() -> Vec<LintRuleEntry> {
    let arena = LocalArena::new();
    let settings = |integrations: IntegrationSet| Settings {
        php_version: PhpFloor::NEWEST,
        integrations,
        ..Settings::default()
    };

    // With every integration on, so that what is left off is what mago itself keeps off.
    let everything = settings(IntegrationSet::all());
    let on_in_mago = Linter::new(&arena, &everything, None, false)
        .rules()
        .iter()
        .map(|rule| rule.code())
        .collect::<std::collections::HashSet<_>>();

    let unasked = LintSelection {
        categories: LintCategory::UNASKED,
        ..LintSelection::default()
    };

    let mut entries = Linter::new(&arena, &everything, None, true)
        .rules()
        .iter()
        .map(|rule| {
            let meta = rule.meta();
            let category = LintCategory::of(meta.category);
            let mut needs = Vec::new();
            integrations_named(meta.requirements, &mut needs);
            let on = on_in_mago.contains(meta.code);
            LintRuleEntry {
                code: meta.code,
                category,
                about: first_paragraph(meta.description),
                on_in_mago: on,
                unasked: on && unasked.wants(meta.code, category),
                needs,
                held_back: PREFERENCE_IN_A_FACTUAL_CATEGORY.contains(&meta.code),
                narrowed: NARROWED
                    .iter()
                    .find(|(code, _)| *code == meta.code)
                    .map(|(_, what)| *what),
            }
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| {
        (
            LintCategory::ALL
                .iter()
                .position(|category| *category == entry.category),
            entry.code,
        )
    });
    entries
}

/// The description's first paragraph with its line breaks taken out, which is the sentence or two
/// that says what the rule is for; the rest is mago's argument for it.
fn first_paragraph(description: &str) -> String {
    description
        .trim()
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every integration a rule's requirements name, wherever in them. No rule mago has asks for two
/// at once, so "any of these" is how the reference reads them.
fn integrations_named(requirements: RuleRequirements, out: &mut Vec<String>) {
    match requirements {
        RuleRequirements::Integration(integration) => out.push(format!("{integration:?}")),
        RuleRequirements::Any(all) | RuleRequirements::All(all) => {
            for requirement in all {
                integrations_named(*requirement, out);
            }
        }
        RuleRequirements::PHPVersion(_) | RuleRequirements::None => {}
    }
}
