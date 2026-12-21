//! What a finding means, under the cursor that rests on it.
//!
//! A diagnostic's message is one line of plain text about one site, and what the check is *for* was
//! in `docs/checks.md`, where nobody writing PHP is looking. A hover is markdown and is already
//! asked for at the squiggle, so the explanation goes there: what the rule reports, and for a lint
//! rule the two examples its author wrote.
//!
//! From the findings last published and never from the checks run again. A hover is answered in a
//! fifth of a millisecond and the checks take tens of them -- and the finding to explain is the one
//! on the screen.

use std::{
    collections::HashMap,
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

use lspkit_runtime::protocol::ls_types::{Diagnostic, NumberOrString, Position, Range};
use phrost_syntax_features::lint::catalogue::LintRuleEntry;

/// Where the findings on the screen are and which rule each is, for the buffers that are open.
///
/// Codes and ranges only; the messages are the client's already.
#[derive(Debug, Default)]
pub(crate) struct Published {
    files: Mutex<HashMap<PathBuf, Held>>,
}

#[derive(Debug)]
struct Held {
    version: i32,
    findings: Vec<(Range, String)>,
}

impl Published {
    /// Remembers what was just sent for a buffer, in place of what was sent before.
    pub(crate) fn sent(&self, path: &Path, version: i32, findings: &[Diagnostic]) {
        let findings = findings
            .iter()
            .filter_map(|finding| match &finding.code {
                Some(NumberOrString::String(code)) => Some((finding.range, code.clone())),
                _ => None,
            })
            .collect();
        self.held()
            .insert(path.to_path_buf(), Held { version, findings });
    }

    pub(crate) fn closed(&self, path: &Path) {
        self.held().remove(path);
    }

    /// Each rule with a finding at `position`, once, with the first range it was reported at.
    ///
    /// Nothing for a buffer edited since: its findings are about text that has moved.
    pub(crate) fn at(&self, path: &Path, version: i32, position: Position) -> Vec<(Range, String)> {
        let held = self.held();
        let Some(held) = held.get(path).filter(|held| held.version == version) else {
            return Vec::new();
        };
        let mut found: Vec<(Range, String)> = Vec::new();
        for (range, code) in &held.findings {
            if range.start <= position
                && position <= range.end
                && !found.iter().any(|(_, seen)| seen == code)
            {
                found.push((*range, code.clone()));
            }
        }
        found
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Held>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the rule behind `code` is for, as markdown; `None` for a code with nothing written.
pub(crate) fn explanation(code: &str) -> Option<String> {
    static CHECKS: OnceLock<Vec<phrost_analysis::CheckEntry>> = OnceLock::new();
    static RULES: OnceLock<Vec<LintRuleEntry>> = OnceLock::new();

    if let Some(check) = CHECKS
        .get_or_init(phrost_analysis::check_catalogue)
        .iter()
        .find(|check| check.codes.contains(&code))
    {
        return Some(format!("**`{code}`** — {}", check.about));
    }
    let rule =
        RULES
            .get_or_init(|| {
                phrost_syntax_features::lint::catalogue::catalogue(
                    &crate::Workspace::known_frameworks(),
                )
            })
            .iter()
            .find(|rule| rule.code == code)?;
    let mut out = format!("**`{code}`** — {}", rule.about);
    for (label, example) in [
        ("Instead of", rule.bad_example),
        ("Write", rule.good_example),
    ] {
        let example = example.trim();
        if !example.is_empty() {
            let _ = write!(out, "\n\n{label}:\n\n```php\n{example}\n```");
        }
    }
    Some(out)
}
