//! `docs/checks.md`: every check and every lint rule a project can name, rendered from the code.
//!
//! Rendered rather than written, because a reference that is written goes stale at the next check
//! added or the next mago version, and nothing says so. The test beside this holds the file in the
//! repository to what this prints, so a change that moves the reference fails until the file is
//! taken again with `UPDATE_EXPECT=1`.

use std::fmt::Write as _;

use phrost_analysis::{CheckEntry, Reads, check_catalogue};
use phrost_syntax_features::lint::{LintCategory, catalogue::LintRuleEntry};

pub(crate) fn run() -> Result<(), String> {
    print!("{}", Reference::render());
    Ok(())
}

struct Reference;

/// One table of checks, and which checks it holds.
struct Section {
    title: &'static str,
    intro: &'static str,
    holds: fn(&CheckEntry) -> bool,
}

impl Reference {
    fn render() -> String {
        let mut out = String::new();
        out.push_str(HEADER);
        Self::checks(&mut out, &check_catalogue());
        Self::rules(
            &mut out,
            &phrost_syntax_features::lint::catalogue::catalogue(
                &phrost_lsp::Workspace::known_frameworks(),
            ),
        );
        out
    }

    fn checks(out: &mut String, checks: &[CheckEntry]) {
        out.push_str(CHECKS_HEADER);
        let sections = [
            Section {
                title: "Always on",
                intro: "Reported in every project unless a code is named in `off`.",
                holds: |check| check.reads == Reads::Php && check.asked_for.is_none(),
            },
            Section {
                title: "When asked for",
                intro: "Reported only once the code is named in `on`: a house standard, or a precision \
                 a project opts into.",
                holds: |check| check.reads == Reads::Php && check.asked_for.is_some(),
            },
            Section {
                title: "Templates",
                intro: "Read from a template as written, rather than from the PHP its dialect makes of it.",
                holds: |check| check.reads == Reads::Templates,
            },
            Section {
                title: "Configuration files",
                intro: "Read from a framework's YAML, which is not PHP.",
                holds: |check| check.reads == Reads::ConfigFiles,
            },
        ];
        for Section {
            title,
            intro,
            holds,
        } in sections
        {
            let _ = write!(out, "\n### {title}\n\n{intro}\n\n");
            out.push_str("| Code | What it reports |\n| --- | --- |\n");
            for check in checks.iter().filter(|check| holds(check)) {
                let codes = check
                    .codes
                    .iter()
                    .map(|code| format!("`{code}`"))
                    .collect::<Vec<_>>()
                    .join("<br>");
                let _ = writeln!(out, "| {codes} | {} |", Self::cell(check.about));
            }
        }
    }

    fn rules(out: &mut String, rules: &[LintRuleEntry]) {
        let unasked = LintCategory::UNASKED
            .iter()
            .map(|category| format!("`{}`", category.as_str()))
            .collect::<Vec<_>>()
            .join(" and ");
        let _ = write!(
            out,
            "{RULES_HEADER}\nWith no `categories` in `phrost.toml`, the categories that run are \
             {unasked}.\n"
        );
        for category in LintCategory::ALL {
            let in_category = rules
                .iter()
                .filter(|rule| rule.category == *category)
                .collect::<Vec<_>>();
            if in_category.is_empty() {
                continue;
            }
            let _ = write!(
                out,
                "\n### {} ({})\n\n| Code | By default | What it reports |\n| --- | --- | --- |\n",
                category.as_str(),
                in_category.len(),
            );
            for rule in in_category {
                let mut about = Self::cell(&rule.about);
                if let Some(narrowed) = rule.narrowed {
                    let _ = write!(about, "<br>*phrost leaves out:* {}", Self::cell(narrowed));
                }
                let _ = writeln!(
                    out,
                    "| `{}` | {} | {about} |",
                    rule.code,
                    Self::default_of(rule)
                );
            }
        }
    }

    /// What a project with no `phrost.toml` gets, and what it takes to change that.
    fn default_of(rule: &LintRuleEntry) -> String {
        if let Some(needs) = &rule.never {
            return format!("never: needs {needs}, which phrost does not detect");
        }
        let mut said = if rule.unasked {
            "on".to_owned()
        } else if !rule.on_in_mago {
            "off; name in `on`".to_owned()
        } else if rule.held_back {
            "held back; name in `on`".to_owned()
        } else {
            "with its category".to_owned()
        };
        if !rule.needs.is_empty() {
            let _ = write!(said, ", in {} projects", rule.needs.join(" or "));
        }
        if let Some(php) = &rule.php {
            let _ = write!(said, ", on PHP {php}+");
        }
        said
    }

    /// Text that sits in one table cell.
    fn cell(text: &str) -> String {
        text.replace('|', "\\|")
    }
}

const HEADER: &str = "\
# Checks and lint rules

Every finding phrost reports carries a code, and every code below can be switched in
`phrost.toml` at the project root:

```toml
[lint]
categories = [\"safety\", \"security\", \"correctness\"] # lint rules, by category
on = [\"possibly-absent-key\", \"no-empty-catch-clause\"]  # these, whatever the defaults say
off = [\"strict-types\"]                                  # never these
```

`off` wins over `on`, and both win over a category. The server reads the file again when it
changes; there is no need to restart it.

One finding the project means to keep is marked where it is, with the code and the reason:

```php
// phrost: allow no-eval -- runs the code a permitted administrator pastes on /devel/php
print eval($code);
```

The marker covers the statement or class member directly below it, with its docblock, names each
code it allows (there is no `all`), and works for every code in this file. Two codes report on the markers
themselves: `allow-without-reason`, for a marker with nothing after `--`, which allows nothing; and
`unused-allow`, for a code that allowed nothing in its statement -- the finding it excused is gone,
or the code is misspelt or switched off. Both can be named in `off`.

This file is generated by `phrost checks` and checked by a test. Do not edit it by hand: after a
change to a check or a mago upgrade, run `UPDATE_EXPECT=1 cargo test -p phrost-cli reference` to
take it again.
";

const CHECKS_HEADER: &str = "
## phrost's own checks

What the index can prove about the code: types, names, members, what a call returns. These do not
belong to a lint category; each runs or not by its code alone.
";

const RULES_HEADER: &str = "
## Lint rules

What one file can tell on its own, from mago's linter. phrost chooses which run, and narrows a few
where the rule reports code that is right.

- **on** -- reported in a project with no `phrost.toml`.
- **with its category** -- reported once its category is in `categories`, or its code in `on`.
- **in Laravel projects**, **in PHPUnit projects**, ... -- only where phrost finds that framework.
- **on PHP 8.2+** -- only where the project's oldest PHP, from composer's `require.php`, is that
  version or newer, since the rule advises something the version added.
- **never** -- the rule needs an integration phrost has no framework detection for.
- **held back** -- its category says fact and its content says preference, so phrost keeps it off
  until its code is named in `on`.
- **off** -- mago itself keeps it off; it runs only when its code is named in `on`.
";

#[cfg(test)]
mod tests;
