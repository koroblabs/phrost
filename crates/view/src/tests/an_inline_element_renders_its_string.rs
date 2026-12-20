//! A render array carrying its template as a string -- Drupal's `inline_template` element -- makes
//! that string a template in whatever quotes it is written, with the variables the `#context`
//! literal beside it hands over. A string the element does not render is not one, nor is a string
//! whose text Twig would read differently from the source: an escape, or a double-quoted `$`. The
//! value may reach its string through a local, a property's default or a method of the class.

use expect_test::expect;
use phrost_harness::{OpenScope, World};
use phrost_model::TextSize;
use phrost_testkit::FixtureSpec;

use crate::{
    IndexView,
    twig::{TwigOrigin, TwigSymbolKind},
};

const PHP: &str = r#"
//- /src/Receipt.php
<?php
namespace App;

class Address
{
    public function getCity(): string { return ''; }
}

class Receipt
{
    private string $footer = '<small>{{ note }}</small>';

    private function header(): string
    {
        return '<header>{{ shop }}</header>';
    }

    public function build(Address $address, int $total): array
    {
        $title = 'Paid';
        $line = '<li>{{ item }}</li>';
        $unused = '<li>{{ never }}</li>';
        return [
            'head' => [
                '#type' => 'inline_template',
                '#template' => '<h2>{{ heading|upper }}</h2>',
                '#context' => ['heading' => $title],
            ],
            'where' => [
                '#type' => 'inline_template',
                '#template' => "<p>{{ address.city }} {{ address.town }}</p>",
                '#context' => ['address' => $address],
            ],
            'sum' => [
                '#type' => 'inline_template',
                '#template' => <<<TWIG
                    <b>{{ total|format_money }}</b>
                  TWIG,
                '#context' => ['total' => $total],
            ],
            'plain' => ['#markup' => '<i>{{ not_a_template }}</i>'],
            'line' => [
                '#type' => 'inline_template',
                '#template' => $line,
                '#context' => ['item' => $total],
            ],
            'foot' => [
                '#type' => 'inline_template',
                '#template' => $this->footer,
                '#context' => ['note' => $title],
            ],
            'top' => [
                '#type' => 'inline_template',
                '#template' => $this->header(),
                '#context' => ['shop' => $address],
            ],
            'escaped' => [
                '#type' => 'inline_template',
                '#template' => '<i>{{ \'it\'s\' }}</i>',
            ],
            'joined' => [
                '#type' => 'inline_template',
                '#template' => '<i>{{ first }}' . $title . '{{ last }}</i>',
            ],
            'interpolated' => [
                '#type' => 'inline_template',
                '#template' => "<i>{{ $title }}</i>",
            ],
        ];
    }
}
"#;

#[test]
fn an_inline_element_renders_its_string_with_its_context() {
    let world = World::build_with(&FixtureSpec::parse(PHP), |world| {
        world.add_twig_loader("template", "template path", "template namespace");
        world
            .contracts_mut()
            .bind_render_array(phrost_index::RenderArrayRule {
                key: "#theme".into(),
                catalog: "theme".into(),
                prefix: "#".into(),
                own: ["#theme".into(), "#type".into()].into(),
                file_name: None,
                declared_in: None,
                inline: Some(phrost_index::InlineElement {
                    type_key: "#type".into(),
                    type_value: "inline_template".into(),
                    template_key: "#template".into(),
                    context_key: "#context".into(),
                }),
            });
    });
    let file = world.file_id("src/Receipt.php");
    let open = world.open(OpenScope::EveryFile, None);
    let view = IndexView::in_file(world.skeleton(), &open, file);
    let text = world.text_of(file);
    let mut out = String::new();
    for template in view.embedded_twigs() {
        let kept = template.trim();
        out.push_str(&format!("template: {kept}\n"));
    }
    for word in [
        "heading|",
        "address.city",
        "city }}",
        "total|",
        "item }}",
        "note }}",
        "shop }}",
    ] {
        let at = text.find(word).unwrap_or(0) + 1;
        let answer = match view.embedded_twig_symbol_at(TextSize::try_from(at).unwrap_or_default())
        {
            None => "(nothing)".to_owned(),
            Some(found) => {
                let ty = found.ty.as_deref().unwrap_or("?");
                match &found.kind {
                    TwigSymbolKind::Variable { origin, .. } => match origin {
                        TwigOrigin::Rendered { file, range, .. } => format!(
                            "variable: {ty} (handed over at {})",
                            world.render_range(*file, *range)
                        ),
                        other => format!("variable: {ty} ({other:?})"),
                    },
                    TwigSymbolKind::Member { location, .. } => {
                        format!("member {}: {ty}", location.fqn)
                    }
                    other => format!("{other:?}"),
                }
            }
        };
        out.push_str(&format!("{word} {answer}\n"));
    }
    let (problems, missing) = view.embedded_twig_problems();
    for problem in problems {
        let name = text.get(problem.range.clone()).unwrap_or("?");
        out.push_str(&format!("problem: {name} at {:?}\n", problem.range));
    }
    for missing in missing {
        out.push_str(&format!("missing {} on {}\n", missing.name, missing.class));
    }
    expect![[r#"
        template: <small>{{ note }}</small>
        template: <header>{{ shop }}</header>
        template: <li>{{ item }}</li>
        template: <h2>{{ heading|upper }}</h2>
        template: <p>{{ address.city }} {{ address.town }}</p>
        template: <b>{{ total|format_money }}</b>
        heading| variable: non-falsy-string (handed over at 27:32-27:41)
        address.city variable: Address (handed over at 32:32-32:41)
        city }} member getCity: string
        total| variable: int (handed over at 39:32-39:39)
        item }} variable: int (handed over at 45:32-45:38)
        note }} variable: non-falsy-string (handed over at 50:32-50:38)
        shop }} variable: Address (handed over at 55:32-55:38)
        missing town on App\Address
    "#]]
    .assert_eq(&out);
}
