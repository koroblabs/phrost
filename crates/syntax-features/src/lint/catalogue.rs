//! Every rule the linter has, as a person deciding what to switch on reads about it.
//!
//! Asked of mago's own registry rather than listed here: a list would go stale at the next mago
//! version, and `docs/checks.md` is rendered from this, so a stale list would be a reference that
//! lies. What phrost decides on top -- which categories run unasked, which rules it holds back,
//! which findings it narrows -- is read from the same constants `lint` itself goes by.

use mago_allocator::LocalArena;
use mago_linter::{
    Linter,
    integration::{Integration, IntegrationSet},
    requirements::RuleRequirements,
    settings::Settings,
};
use mago_php_version::PHPVersion;

use super::{LintCategory, LintSelection, PREFERENCE_IN_A_FACTUAL_CATEGORY, php_floor::PhpFloor};

/// One rule.
#[derive(Clone, Debug)]
pub struct LintRuleEntry {
    pub code: &'static str,
    pub category: LintCategory,
    /// The first paragraph of mago's description, on one line.
    pub about: String,
    /// Code the rule reports, and the same code as the rule would have it. mago's own.
    pub bad_example: &'static str,
    pub good_example: &'static str,
    /// Whether mago runs the rule unless told not to. A rule mago keeps off runs only when a
    /// project names it in `on`.
    pub on_in_mago: bool,
    /// The integrations the rule needs, any one of them, by mago's name for each -- only those
    /// phrost can turn on, which it does for a framework it finds in the project.
    pub needs: Vec<String>,
    /// The integrations the rule needs when phrost turns none of them on, so that nothing, naming
    /// it in `on` included, makes it run.
    pub never: Option<String>,
    /// The oldest PHP a project has to say it runs on for the rule to speak, as `8.2`: a rule
    /// advising something a version added is held to the project's floor (see `PhpFloor`).
    pub php: Option<String>,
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
        "A value that cannot be a credential: three characters or fewer, one holding a space, a \
         path or route, a word in a non-Latin script, validation rules such as \
         `'required|string'`, the key's own name, a type or cast name such as `'hashed'`, a \
         placeholder, an entity tag, a password hash, a message in a file of messages, and in a test a value typed as words, such \
         as `'api-secret'`, or a JSON document of such -- one that looks generated or chosen \
         stays reported there too.",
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
        "no-dead-store",
        "A write through a variable bound by reference, an element written by destructuring \
         (`[$row['a'], $row['b']] = ...`), and a store overwritten only on the right of `&&`, \
         `||`, `??` or a ternary branch.",
    ),
    (
        "no-redundant-variable",
        "A write through a variable bound by reference (`$cursor = &$data; ... $cursor = $value`), \
         and an element written by destructuring.",
    ),
    (
        "no-empty-catch-clause",
        "A `catch` whose block holds a comment saying why it is empty.",
    ),
    (
        "inline-variable-return",
        "An assignment whose docblock types the variable (`/** @var list<Row> $rows */`): a \
         `return` takes no `@var`, so inlining it loses the type.",
    ),
    (
        "sensitive-parameter",
        "A parameter whose type admits only objects, such as `Token $token` or `?TokenInterface \
         $token`: a stack trace prints an object as its class name.",
    ),
    (
        "no-global",
        "A global the framework sets on every request and reads the same way, such as Drupal's \
         `$base_url`, read with `global` or `$GLOBALS['base_url']`.",
    ),
];

/// Every rule mago has, sorted by category and then by code.
///
/// `frameworks` are the ids phrost's framework providers answer to, which are what `lint` is handed
/// as integrations: a rule needing an integration none of them names never runs.
pub fn catalogue(frameworks: &[&str]) -> Vec<LintRuleEntry> {
    let reachable = frameworks
        .iter()
        .filter_map(|id| id.parse::<Integration>().ok())
        .collect::<Vec<_>>();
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
            let mut named = Vec::new();
            integrations_named(meta.requirements, &mut named);
            let needs = named
                .iter()
                .filter(|integration| reachable.contains(integration))
                .map(|integration| format!("{integration:?}"))
                .collect::<Vec<_>>();
            let never = (!named.is_empty() && needs.is_empty()).then(|| {
                named
                    .iter()
                    .map(|integration| format!("{integration:?}"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            });
            let php = (category != LintCategory::Deprecation)
                .then(|| meta.requirements.php_version_ranges())
                .and_then(|ranges| ranges.iter().find_map(|range| range.min))
                // 7.0 is the oldest version any of mago's rules is gated on, and a project whose
                // floor is older still is rare enough that saying so on every such rule is noise.
                .filter(|min| *min > PHPVersion::PHP70)
                .map(|min| format!("{}.{}", min.major(), min.minor()));
            let on = on_in_mago.contains(meta.code);
            LintRuleEntry {
                code: meta.code,
                category,
                about: first_paragraph(meta.description),
                bad_example: meta.bad_example,
                good_example: meta.good_example,
                on_in_mago: on,
                unasked: on && never.is_none() && unasked.wants(meta.code, category),
                needs,
                never,
                php,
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
fn integrations_named(requirements: RuleRequirements, out: &mut Vec<Integration>) {
    match requirements {
        RuleRequirements::Integration(integration) => out.push(integration),
        RuleRequirements::Any(all) | RuleRequirements::All(all) => {
            for requirement in all {
                integrations_named(*requirement, out);
            }
        }
        RuleRequirements::PHPVersion(_) | RuleRequirements::None => {}
    }
}
