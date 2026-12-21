//! What the two actions that create a file are rendered as: the file, and the edited one.

use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::code_actions;

/// The action whose title starts with `title`, asked at `@at@`: its title, the file it creates and
/// the asked file afterwards.
pub(super) fn offered(fixture: &str, title: &str, setup: impl FnOnce(&mut World)) -> String {
    let spec = FixtureSpec::parse(fixture);
    let mut world = World::build(&spec);
    world.set_namespace_rules(&[("App\\", "src"), ("App\\Tests\\", "tests")]);
    setup(&mut world);
    let position = spec.markers().position("at");
    let file = world.file_id(&position.path);

    let rendered = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        let request = crate::ActionRequest {
            view: &view,
            at: phrost_model::TextRange::empty(position.offset),
            only: &[],
            asked: Default::default(),
            other_files: None,
            deliberate: None,
        };
        let Some(action) = code_actions(&request)
            .into_iter()
            .find(|action| action.title.starts_with(title))
        else {
            return "(nothing offered)\n".to_owned();
        };
        let created = action.creates.expect("the action creates a file");

        let mut text = world.text_of(file).to_owned();
        let mut edits = action.edits.clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        for edit in edits {
            let range = usize::from(edit.range.start())..usize::from(edit.range.end());
            text.replace_range(range, &edit.text);
        }
        let root = world.skeleton().root().expect("a fixture has a root");
        let path = created.path.strip_prefix(root).expect("inside the project");
        let edited = match action.edits.is_empty() {
            true => String::new(),
            false => format!("----\n{text}"),
        };
        format!(
            "{}\n---- {}\n{}{edited}",
            action.title,
            path.display(),
            created.text
        )
    });

    spec.markers().assert_all_used();
    rendered
}
