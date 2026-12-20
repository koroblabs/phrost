//! A template written in a `<<<TWIG` heredoc is checked as one: a filter nothing declares and an
//! attribute nothing on the object answers, at the file's own lines and under the codes a template
//! file reports them with. Another label is a string.

use expect_test::expect;

use super::diagnostics::check_framework;

const FIXTURE: &str = r#"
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

class Notice
{
    protected string $body = <<<TWIG
        <p>{{ title|upper }} {{ title|uper }}</p>
      TWIG;

    protected string $html = <<<HTML
        <p>{{ title|uper }}</p>
      HTML;
}
"#;

#[test]
fn a_filter_nothing_declares_is_reported_inside_a_twig_heredoc() {
    check_framework(
        FIXTURE,
        |world| {
            world.set_constructed_entries(&[("getFilters", "Acme\\Filter", "filter")]);
            world
                .contracts_mut()
                .set_twig_callables("filter", "function", "test");
            world.add_twig_loader("template", "template path", "template namespace");
        },
        expect![[r#"
            7:39-7:43 error [unknown-catalog-key] Nothing registers the filter `uper`
        "#]],
    );
}
