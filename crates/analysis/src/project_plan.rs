//! A change to the whole project, worked out one file at a time.
//!
//! A plan is made from the declaration; every file that may hold a use answers for itself, in any
//! order and in parallel; and the plan puts the answers together, or refuses with the one place
//! that stands in the way. Half of such a change is worse than none, so there is no third outcome.

use phrost_model::{FileId, TextRange};
use phrost_view::{IndexView, MemberAccessOutcome, MemberKind};

use crate::{FileEdits, OtherFile, OtherFiles, SweepQuery, TextEdit};

pub trait ProjectPlan {
    /// What one file says.
    type Answer;

    /// What a project-wide sweep looks for.
    fn query(&self) -> &SweepQuery;

    /// What the file `view` is of has to change. `None` for a view of no file.
    fn in_file(&self, view: &IndexView<'_>) -> Result<Option<Self::Answer>, ChangeRefused>;

    fn edits(answer: &Self::Answer) -> &[TextEdit];

    /// The whole change, once every file has answered. `read` gives a configuration file's text.
    fn finish(
        &self,
        answers: Vec<Self::Answer>,
        read: OtherFiles<'_>,
    ) -> Result<ProjectChange, ChangeRefused>;

    /// Files to ask [`Self::in_file_above`] of, whoever wrote them.
    fn above(&self) -> &[FileId];

    /// What a file that is not to change has to say about it.
    fn in_file_above(&self, view: &IndexView<'_>) -> Result<Option<Self::Answer>, ChangeRefused>;
}

/// Why a change cannot be made, and the place that stands in its way.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChangeRefused {
    pub why: String,
    pub at: Option<(OtherFile, TextRange)>,
}

impl ChangeRefused {
    pub(crate) fn because(why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            at: None,
        }
    }

    pub(crate) fn here(view: &IndexView<'_>, at: TextRange, why: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            at: view
                .current_file_id()
                .map(|file| (OtherFile::Indexed(file), at)),
        }
    }
}

/// Every edit a change comes to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ProjectChange {
    pub files: Vec<FileEdits>,
    /// What was left for a person to look at.
    pub notes: Vec<String>,
}

/// How many calls to `name` in the file are on a value nobody knows the class of. `reached` are the
/// ones that were told.
pub(crate) fn calls_on_unknown(view: &IndexView<'_>, name: &str, reached: &[TextRange]) -> usize {
    view.member_accesses_named(name, MemberKind::Method)
        .iter()
        .filter(|access| !reached.contains(&access.range))
        .filter(|access| {
            matches!(
                access.outcome,
                MemberAccessOutcome::UnknownReceiver
                    | MemberAccessOutcome::UnknownClass { .. }
                    | MemberAccessOutcome::IncompleteHierarchy { .. }
            )
        })
        .count()
}

/// What to say of a method some relative may call as `$this->$name()`, which no search finds.
pub(crate) fn may_be_called_by_a_computed_name(name: &str) -> String {
    format!(
        "Its class calls a method by a name it works out as it runs: check that it is never \
         `{name}`."
    )
}
