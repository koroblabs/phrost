//! The tags of a template written in a PHP string, drawn over the markup the syntax layer painted
//! there: `{{ loanCode }}` is a variable inside a `TWIG` heredoc, a filter is a function, and an
//! attribute value holding a tag keeps its quotes in the string colour around it.

use expect_test::expect;

use super::semantic_tokens::check;

#[test]
fn a_heredocs_tags_are_drawn_over_its_markup() {
    check(
        r#"
//- /src/Notice.php
<?php
namespace App;

final class Notice
{
    protected string $template = <<<TWIG
      <p>Parcel #{{ parcelCode }} is ready.</p>
      <a href="{{ trackUrl }}">{{ trackUrl|upper }}</a>
      {% if late %}<b>late</b>{% endif %}
    TWIG;
}
"#,
        expect![[r#"
            <?php              Keyword
            namespace          Keyword
            App                Namespace
            final              Keyword
            class              Keyword
            Notice             Class
            protected          Keyword
            string             Type
            $template          Property
            <<<TWIG            Str
            p                  Type
            {{                 Keyword
            parcelCode         Variable
            }}                 Keyword
            p                  Type
            a                  Type
            href               Property
            "                  Str
            {{                 Keyword
            trackUrl           Variable
            }}                 Keyword
            "                  Str
            {{                 Keyword
            trackUrl           Variable
            upper              Function
            }}                 Keyword
            a                  Type
            {%                 Keyword
            if                 Keyword
            late               Variable
            %}                 Keyword
            b                  Type
            b                  Type
            {%                 Keyword
            endif              Keyword
            %}                 Keyword
                TWIG           Str
        "#]],
    );
}
