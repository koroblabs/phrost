//! Writing the test class for a class that has none.
//!
//! Where it goes and what it extends is [`planned_test`](phrost_view::IndexView::planned_test).
//! Each method marks itself incomplete, so the runner lists what is left to write rather than
//! passing it.

use super::{
    ActionKind, ActionSubject, CodeAction, NewFile, Offer, SubjectSites,
    new_file::{PhpFile, Style},
};

pub(super) struct CreateTest;

impl Offer for CreateTest {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::ClassDeclaration
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        let Some(planned) = view.planned_test(sites.at()) else {
            return;
        };
        let style = Style::named(view.house_style());
        let base = phrost_model::short_name(&planned.base);
        let imports = [format!("use {};", planned.base)];
        let members: Vec<String> = planned
            .methods
            .iter()
            .map(|name| {
                style.method(
                    &format!("public function {name}(): void"),
                    "self::markTestIncomplete();",
                )
            })
            .collect();
        let text = PhpFile {
            strict_types: planned.strict_types,
            namespace: Some(&planned.namespace),
            imports: &imports,
            header: format!("final class {}Test extends {base}", planned.class),
            members: &members,
        }
        .written(style);

        out.push(CodeAction {
            title: format!("Create a test for {}", planned.class),
            edits: Vec::new(),
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: Some(NewFile {
                path: planned.path,
                text,
            }),
        });
    }
}
