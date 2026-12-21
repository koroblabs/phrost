//! Offers whose edits may land in a file other than the one asked about, rendered file by file.

use std::fmt::Write as _;

use expect_test::Expect;
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

/// The quick fixes at the marker whose title starts with `titled`, with other files' text supplied
/// the way the server supplies it. Each edit is shown applied, as the lines it touches in the file
/// it edits and the one line after them.
pub(super) fn check_across(fixture: &str, marker: &str, titled: &str, expect: Expect) {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let position = spec.markers().position(marker);
    let file = world.file_id(&position.path);
    let read = |other: &crate::OtherFile| match other {
        crate::OtherFile::Indexed(file) => Some(std::sync::Arc::<str>::from(world.text_of(*file))),
        crate::OtherFile::Configuration(_) => None,
    };

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[crate::ActionKind::QuickFix],
            asked: Default::default(),
            other_files: Some(crate::OtherFiles(&read)),
            deliberate: None,
        };
        let mut out = String::new();
        for action in crate::code_actions(&request) {
            if !action.title.starts_with(titled) {
                continue;
            }
            let _ = writeln!(out, "- {}", action.title);
            let edits = action.edits.iter().map(|edit| (file, edit)).chain(
                action.elsewhere.iter().flat_map(|other| {
                    let crate::OtherFile::Indexed(target) = other.file else {
                        panic!("no offer here edits a configuration file");
                    };
                    other.edits.iter().map(move |edit| (target, edit))
                }),
            );
            for (target, edit) in edits {
                let text = world.text_of(target);
                let (start, end) = (
                    usize::from(edit.range.start()),
                    usize::from(edit.range.end()),
                );
                let applied = format!("{}{}{}", &text[..start], edit.text, &text[end..]);
                let from = applied[..start].rfind('\n').map_or(0, |at| at + 1);
                let written_end = start + edit.text.len();
                let line_end =
                    |at: usize| applied[at..].find('\n').map_or(applied.len(), |to| at + to);
                let mut to = line_end(written_end);
                if to < applied.len() {
                    to = line_end(to + 1);
                }
                let _ = writeln!(out, "    in {}:", world.path_of(target));
                for line in applied[from..to].lines() {
                    let _ = writeln!(
                        out,
                        "    |{}",
                        match line.trim_end() {
                            "" => String::new(),
                            line => format!(" {}", line.replace("    ", "····")),
                        }
                    );
                }
            }
        }
        if out.is_empty() {
            out.push_str("- (nothing on offer)\n");
        }
        out
    });
    spec.markers().assert_all_used();
    expect.assert_eq(&rendered);
}
