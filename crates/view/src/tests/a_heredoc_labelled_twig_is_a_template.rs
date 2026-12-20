//! A heredoc labelled `TWIG` is a template, read where it is: its filters and functions are the
//! PHP their construction names, at the file's own offsets. Another label, the same label in a
//! comment, and the text around the body are not.

use expect_test::expect;
use phrost_harness::{OpenScope, World};
use phrost_model::TextSize;
use phrost_testkit::FixtureSpec;

use crate::{IndexView, twig::TwigSymbolKind};

const PHP: &str = r#"
//- /vendor/acme/twig/Core.php
<?php
namespace Acme;

class Core
{
    public function getFilters(): array
    {
        return [new Filter('upper', [self::class, 'upper'])];
    }

    public static function upper(string $value): string { return $value; }
}

//- /src/Notice.php
<?php
namespace App;

// A comment mentioning one, which is not an opener:
// <<<TWIG
class Notice
{
    protected string $template = <<<TWIG
        <p>{{ title|upper }} and {{ title|lower }}</p>
      TWIG;

    protected string $plain = <<<HTML
        <p>{{ title|upper }}</p>
      HTML;

    protected string $quoted = <<<'TWIG'
        {{ name|upper }}
      TWIG;

    public function upper(): string { return 'upper'; }
}
"#;

#[test]
fn the_body_of_a_twig_heredoc_is_read_as_a_template() {
    let world = World::build_with(&FixtureSpec::parse(PHP), |world| {
        world.set_constructed_entries(&[("getFilters", "Acme\\Filter", "filter")]);
        world
            .contracts_mut()
            .set_twig_callables("filter", "function", "test");
    });
    let file = world.file_id("src/Notice.php");
    let open = world.open(OpenScope::EveryFile, None);
    let view = IndexView::in_file(world.skeleton(), &open, file);
    let text = world.text_of(file);
    let path = world.root().join("src/Notice.php");
    let mut out = String::new();
    // Every `upper` in the file, and what each is.
    let mut from = 0;
    while let Some(at) = text[from..].find("upper").map(|at| from + at) {
        from = at + 1;
        let line = text[..at].matches('\n').count();
        let offset = TextSize::try_from(at + 1).unwrap_or_default();
        let answer = match view.embedded_twig_at(offset) {
            None => "not a template".to_owned(),
            Some(template) => {
                assert_eq!(
                    template.len(),
                    text.len(),
                    "the template keeps the file's offsets"
                );
                match view.twig_symbol_at(&path, &template, at + 1) {
                    Some(found) => match &found.kind {
                        TwigSymbolKind::Called(called) => format!(
                            "filter {} at {:?}: {}",
                            called.name,
                            found.range,
                            found.ty.as_deref().unwrap_or("?")
                        ),
                        other => format!("{other:?}"),
                    },
                    None => "a template, nothing there".to_owned(),
                }
            }
        };
        out.push_str(&format!("line {line}: {answer}\n"));
    }
    // Which lines each template keeps readable: its body and nothing else.
    for template in view.embedded_twigs() {
        let kept = template
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, _)| at.to_string())
            .collect::<Vec<_>>();
        out.push_str(&format!("template on lines {}\n", kept.join(", ")));
    }
    expect![[r#"
        line 8: filter upper at 162..167: string
        line 12: not a template
        line 16: filter upper at 351..356: string
        line 19: not a template
        line 19: not a template
        template on lines 8
        template on lines 16
    "#]]
    .assert_eq(&out);
}
