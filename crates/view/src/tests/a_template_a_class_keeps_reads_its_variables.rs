//! A `<<<TWIG` template a class keeps in a property reads its variables from what the class -- and
//! every class above it -- writes into the property a project named, as `[[twig.inline]]` states
//! it. A sibling's writes are not its, and neither is a class outside the hierarchy's.

use expect_test::expect;
use phrost_harness::{OpenScope, World};
use phrost_model::TextSize;
use phrost_testkit::FixtureSpec;

use crate::{
    IndexView,
    twig::{TwigOrigin, TwigSymbolKind},
};

const PHP: &str = r#"
//- /src/Link.php
<?php
namespace App;

class Link
{
    public function getHost(): string { return ''; }
}

//- /src/Notice.php
<?php
namespace App;

abstract class Notice
{
    protected array $variables = [];
    protected string $template = '';

    public function __construct(string $number)
    {
        $this->variables = ['number' => $number, 'link' => new Link()];
    }
}

//- /src/Approved.php
<?php
namespace App;

class Approved extends Notice
{
    protected string $template = <<<TWIG
        <p>{{ number }} {{ link.host }} {{ link.hots }} {{ company }} {{ secret }}</p>
      TWIG;

    public function __construct()
    {
        parent::__construct('A-1');
        $this->variables['company'] = 'Acme';
    }
}

//- /src/Withdrawn.php
<?php
namespace App;

class Withdrawn extends Notice
{
    public function __construct()
    {
        parent::__construct('A-2');
        $this->variables['secret'] = 42;
    }
}
"#;

#[test]
fn a_class_template_reads_what_the_class_and_its_parents_write() {
    let world = World::build_with(&FixtureSpec::parse(PHP), |world| {
        world.add_twig_loader("template", "template path", "template namespace");
        world
            .contracts_mut()
            .add_twig_inline("App\\Notice", "template", "variables");
    });
    let file = world.file_id("src/Approved.php");
    let open = world.open(OpenScope::EveryFile, None);
    let view = IndexView::in_file(world.skeleton(), &open, file);
    let text = world.text_of(file);
    let mut out = String::new();
    for word in ["number", "link", "host", "hots", "company", "secret"] {
        let at = text
            .find(&format!("{word} }}"))
            .or_else(|| text.find(word))
            .unwrap_or(0)
            + 1;
        let answer = match view.embedded_twig_symbol_at(TextSize::try_from(at).unwrap_or_default())
        {
            None => "(nothing)".to_owned(),
            Some(found) => {
                let ty = found.ty.as_deref().unwrap_or("?");
                match &found.kind {
                    TwigSymbolKind::Variable { origin, .. } => match origin {
                        TwigOrigin::Rendered { file, range, .. } => {
                            format!(
                                "variable: {ty} (written at {})",
                                world.render_range(*file, *range)
                            )
                        }
                        other => format!("variable: {ty} ({other:?})"),
                    },
                    TwigSymbolKind::Member { location, .. } => {
                        format!("member {}: {ty}", location.fqn)
                    }
                    other => format!("{other:?}"),
                }
            }
        };
        out.push_str(&format!("{word}: {answer}\n"));
    }
    let (_, missing) = view.embedded_twig_problems();
    for missing in missing {
        out.push_str(&format!("missing {} on {}\n", missing.name, missing.class));
    }
    expect![[r#"
        number: variable: string (written at 11:29-11:37)
        link: variable: Link (written at 11:50-11:56)
        host: member getHost: string
        hots: (nothing)
        company: variable: non-falsy-string (written at 13:26-13:35)
        secret: variable: ? (Unbound)
        missing hots on App\Link
    "#]]
    .assert_eq(&out);
}
