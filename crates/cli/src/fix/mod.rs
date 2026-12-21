//! Every fix that needs nobody to choose, over a whole project at once.
//!
//! The editor applies `source.fixAll` to the file being saved, and for one finding that is not
//! enough by construction. A `@throws` written on `load()` is one every caller of `load()` in
//! another file now owes, so documenting a project by saving means opening each file, then each of
//! its callers, then theirs. Here the rounds are a loop: fix what is fixable, index the result,
//! look again, until a round changes nothing.
//!
//! All of it in memory. A file is written once, at the end, and only when what is on disk is still
//! what the first round read -- an editor may be open on the same project.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use phrost_analysis::{AskedFor, Deliberate, FileFixes, check_catalogue, unattended_fixes};
use phrost_syntax_features::allow::Allowances;

use crate::{
    progress::Progress,
    sweep::{Start, Sweep},
};

#[cfg(test)]
mod tests;

/// The most rounds a run makes before it stops and says so.
///
/// Each round carries a `@throws` one call further, so the count is the longest chain of calls
/// between files. A cap only because a loop whose end depends on two rules agreeing needs one.
const MOST_ROUNDS: usize = 50;

pub(crate) struct Options<'a> {
    pub(crate) root: Option<PathBuf>,
    /// The only findings to fix. Empty is what the project reports.
    pub(crate) only: &'a [String],
    pub(crate) dry_run: bool,
    pub(crate) jobs: Option<usize>,
}

pub(crate) fn run(options: Options<'_>) -> Result<(), String> {
    let only = Only::named(options.only)?;
    let jobs = options
        .jobs
        .unwrap_or_else(crate::sweep::default_jobs)
        .max(1);
    let root = match options.root {
        Some(root) => root,
        None => {
            std::env::current_dir().map_err(|error| format!("no working directory: {error}"))?
        }
    };

    let mut progress = Progress::on_stderr();
    progress.say("phrost: discovering files");
    let mut sweep = Sweep::indexed_watching(root, Start::Cold, &mut |done, total| {
        progress.say(&format!("phrost: indexing {done} of {total} files"));
    })?;
    progress.clear();
    for reason in sweep.config_errors() {
        println!("configuration       {reason} (ignored)");
    }

    let project = Project::fixed(&mut sweep, only.as_ref(), jobs, &mut |round| {
        progress.say(&format!("phrost: fixing, round {round}"));
    });
    progress.clear();
    project.report(&sweep, options.dry_run)
}

/// The findings `--only` named, in the shape the checks are asked in.
struct Only {
    codes: Vec<String>,
    /// Every other code: a check that is always on is reported until something switches it off.
    off: Vec<String>,
}

impl Only {
    /// `None` when nothing was named. A code phrost does not have is an error rather than a run that
    /// fixes nothing, which is what a typo would otherwise look like.
    fn named(only: &[String]) -> Result<Option<Self>, String> {
        if only.is_empty() {
            return Ok(None);
        }
        let known: Vec<&str> = check_catalogue()
            .iter()
            .flat_map(|check| check.codes.iter().copied())
            .collect();
        if let Some(unknown) = only.iter().find(|code| !known.contains(&code.as_str())) {
            return Err(format!(
                "no check called {unknown:?} -- `phrost checks` lists them"
            ));
        }
        Ok(Some(Self {
            codes: only.to_vec(),
            off: known
                .into_iter()
                .filter(|code| !only.iter().any(|named| named == code))
                .map(str::to_owned)
                .collect(),
        }))
    }
}

/// One file the run changed, from what was on disk to what should be.
struct Changed {
    before: Arc<str>,
    after: Arc<str>,
    repaired: Vec<Option<&'static str>>,
}

/// What fixing a project came to, before any of it is written.
struct Project {
    changed: BTreeMap<PathBuf, Changed>,
    rounds: usize,
    /// Whether the last round still changed something when [`MOST_ROUNDS`] was reached.
    unsettled: bool,
}

impl Project {
    fn fixed(
        sweep: &mut Sweep,
        only: Option<&Only>,
        jobs: usize,
        progress: &mut dyn FnMut(usize),
    ) -> Self {
        let files = sweep.files(None);
        let mut project = Self {
            changed: BTreeMap::new(),
            rounds: 0,
            unsettled: false,
        };
        loop {
            if project.rounds == MOST_ROUNDS {
                project.unsettled = true;
                return project;
            }
            project.rounds += 1;
            progress(project.rounds);

            let changed = &project.changed;
            let read = |path: &Path| match changed.get(path) {
                Some(held) => Some(Arc::clone(&held.after)),
                // Strictly decoded, unlike an index's read: a file in another encoding would come
                // back with its bytes replaced, and this command writes what it read.
                None => std::fs::read_to_string(path).ok().map(Arc::from),
            };
            let root = sweep.root().to_path_buf();
            let found = sweep.each_read_by(
                &read,
                &files,
                jobs,
                |visit| {
                    // A template is read as the PHP its dialect makes of it, so an edit to that text
                    // is not an edit to the file.
                    if visit.view.is_template() {
                        return None;
                    }
                    let asked = match only {
                        Some(only) => AskedFor {
                            codes: &only.codes,
                            off: &only.off,
                        },
                        None => visit.asked_for(),
                    };
                    let view = visit.view.afresh();
                    let marked = Allowances::read(visit.text);
                    let deliberate = |code: &str, at| marked.covers(code, at);
                    let fixes = unattended_fixes(&view, asked, Some(Deliberate(&deliberate)));
                    if fixes.edits.is_empty() {
                        return None;
                    }
                    let after: Arc<str> = Arc::from(applied(visit.text, &fixes));
                    let path = root.join(visit.display);
                    Some((path, Arc::<str>::from(visit.text), after, fixes.repaired))
                },
                &mut |_| {},
            );

            let mut settled = true;
            for (path, before, after, repaired) in found.into_iter().flatten() {
                settled = false;
                sweep.reindex(&path, Arc::clone(&after));
                let held = project.changed.entry(path).or_insert_with(|| Changed {
                    before,
                    after: Arc::clone(&after),
                    repaired: Vec::new(),
                });
                held.after = after;
                held.repaired.extend(repaired);
            }
            if settled {
                return project;
            }
        }
    }

    /// Writes the files, unless this is a dry run, and says what happened to each.
    fn report(&self, sweep: &Sweep, dry_run: bool) -> Result<(), String> {
        let mut by_code: BTreeMap<&str, usize> = BTreeMap::new();
        let mut written = 0_usize;
        let mut failed = Vec::new();
        for (path, changed) in &self.changed {
            let display = path.strip_prefix(sweep.root()).unwrap_or(path).display();
            if !dry_run && let Err(reason) = changed.write(path) {
                failed.push(format!("{display}: {reason}"));
                continue;
            }
            written += 1;
            println!("{display}: {} fixed", changed.repaired.len());
            for code in &changed.repaired {
                *by_code.entry(code.unwrap_or("other")).or_default() += 1;
            }
        }

        if self.changed.is_empty() {
            println!("nothing to fix");
            return Ok(());
        }
        println!();
        println!(
            "{}             {written} file{} in {} round{}",
            if dry_run { "would fix" } else { "fixed    " },
            if written == 1 { "" } else { "s" },
            self.rounds,
            if self.rounds == 1 { "" } else { "s" },
        );
        for (code, count) in &by_code {
            println!("  {code:<24}{count:>8}");
        }
        if self.unsettled {
            println!("stopped after {MOST_ROUNDS} rounds with more to fix -- run it again");
        }
        match failed.is_empty() {
            true => Ok(()),
            false => Err(format!("not written:\n  {}", failed.join("\n  "))),
        }
    }
}

impl Changed {
    fn write(&self, path: &Path) -> Result<(), String> {
        let now = std::fs::read(path).map_err(|error| error.to_string())?;
        if now != self.before.as_bytes() {
            return Err("changed on disk while this ran -- run it again".to_owned());
        }
        std::fs::write(path, self.after.as_bytes()).map_err(|error| error.to_string())
    }
}

/// `text` with the edits made, which are sorted and do not overlap.
fn applied(text: &str, fixes: &FileFixes) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0_usize;
    for edit in &fixes.edits {
        out.push_str(&text[from..usize::from(edit.range.start())]);
        out.push_str(&edit.text);
        from = usize::from(edit.range.end());
    }
    out.push_str(&text[from..]);
    out
}
