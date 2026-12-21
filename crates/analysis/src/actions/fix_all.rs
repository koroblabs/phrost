//! Every fix in the file that can be applied without anybody choosing, as one edit.
//!
//! The protocol's `source.fixAll`, which an editor binds to saving or to a menu entry. What goes in
//! is decided by the offers themselves: an offer says it is [`Offer::unattended`] when applying its
//! *preferred* action changes nothing a person would want to read first -- a `@param` line, an import
//! with one candidate. The nullsafe operator is the counter-example: it repairs a real finding and
//! changes what the code does, and a save must not do that to a file.
//!
//! Non-overlapping by construction. Two fixes whose edits touch -- two inserts at one offset, or a
//! replacement across an insert -- would leave the result to whoever applies them, so the second is
//! left for the next save rather than guessed at.

use phrost_model::{TextRange, TextSize};
use phrost_view::IndexView;

use crate::AskedFor;

use super::{
    ActionKind, ActionRequest, ActionSubject, CodeAction, Deliberate, OFFERS, Offer, SubjectSites,
    TextEdit,
};

/// The fixes one file takes with nobody choosing: the edits, and what each of them repaired.
///
/// What the `source.fixAll` offer turns into one action, and what `phrost fix` applies to a whole
/// project -- one computation, so a save and the command cannot write different things.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FileFixes {
    /// Non-overlapping, in the order they stand in the file.
    pub edits: Vec<TextEdit>,
    /// One entry per fix applied: the code of the finding it repairs, where it repairs one.
    pub repaired: Vec<Option<&'static str>>,
}

/// Every fix in the file `view` is about that needs nobody to choose, for the findings `asked`
/// reports.
///
/// `deliberate` says which of them the file marks as meant, and those are left alone.
pub fn unattended_fixes<'v>(
    view: &'v IndexView<'v>,
    asked: AskedFor<'v>,
    deliberate: Option<Deliberate<'v>>,
) -> FileFixes {
    let mut fixed = FileFixes::default();
    let Some(text) = view.current_text() else {
        return fixed;
    };
    let Ok(end) = TextSize::try_from(text.len()) else {
        return fixed;
    };
    // The same offers, asked about the whole file: what they gate on a range they now gate on
    // everything, and what each marks preferred is what a keystroke would have taken at each
    // site in turn.
    let request = ActionRequest {
        view,
        at: TextRange::new(TextSize::from(0), end),
        only: &[ActionKind::QuickFix],
        asked,
        other_files: None,
        deliberate,
    };
    let everywhere = SubjectSites::unattended(&request);
    let mut fixes = Vec::new();
    for offer in OFFERS {
        if offer.kind() != ActionKind::QuickFix || !offer.unattended() {
            continue;
        }
        if !everywhere.holds(offer.subject()) {
            continue;
        }
        offer.run(&everywhere, &mut fixes);
    }

    let mut taken: Vec<TextRange> = Vec::new();
    // Only fixes for what the project reports. A `@throws` line is a fine thing to offer anywhere
    // and a poor thing to write into every file a person saves, in a project that never asked
    // for the check: Laravel would have gained 2 321 boilerplate tag lines across 419 files.
    let reported = |fix: &CodeAction| fix.fixes.is_none_or(|code| asked.reports(code));
    for fix in fixes
        .into_iter()
        .filter(|fix| fix.preferred && reported(fix))
    {
        if fix
            .edits
            .iter()
            .any(|edit| taken.iter().any(|held| touches(*held, edit.range)))
        {
            continue;
        }
        taken.extend(fix.edits.iter().map(|edit| edit.range));
        fixed.edits.extend(fix.edits);
        fixed.repaired.push(fix.fixes);
    }
    fixed
        .edits
        .sort_by_key(|edit| (edit.range.start(), edit.range.end()));
    fixed
}

pub(super) struct FixAll;

impl Offer for FixAll {
    fn kind(&self) -> ActionKind {
        ActionKind::FixAll
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::WholeFile
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let FileFixes { edits, repaired } =
            unattended_fixes(sites.view(), sites.asked(), sites.deliberate());
        if edits.is_empty() {
            return;
        }

        out.push(CodeAction {
            title: match repaired.len() {
                1 => "Fix the 1 problem phrost can fix".to_owned(),
                many => format!("Fix the {many} problems phrost can fix"),
            },
            edits,
            // Asked for by kind, never taken by a keystroke: a `source` action is something a
            // person or a save asks for.
            preferred: false,
            kind: ActionKind::FixAll,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}

/// Whether two edit ranges cannot be applied together without one deciding the other's place.
///
/// Inclusive at both ends, so two inserts at one offset count: their order would be the applier's.
fn touches(left: TextRange, right: TextRange) -> bool {
    left.start() <= right.end() && right.start() <= left.end()
}
