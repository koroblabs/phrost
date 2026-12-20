//! What each word inside a tag is painted as, read off the words beside it: a tag's name, a filter,
//! an attribute, a method, a function, a mapping's key, an operator spelled as a word, a variable.

use expect_test::expect;

fn render(text: &str) -> String {
    crate::paint::paint(text)
        .iter()
        .map(|painted| format!("{:?} {:?}\n", painted.kind, &text[painted.range.clone()]))
        .collect()
}

#[test]
fn each_word_is_what_its_neighbours_make_it() {
    expect![[r#"
        Delimiter "{{"
        Variable "loanNumber"
        Delimiter "}}"
        Delimiter "{%"
        Keyword "for"
        Variable "row"
        Keyword "in"
        Variable "rows"
        Keyword "if"
        Variable "row"
        Attribute "open"
        Delimiter "%}"
        Delimiter "{{"
        Variable "row"
        Attribute "title"
        Function "upper"
        Delimiter "}}"
        Delimiter "{{"
        Function "path"
        String "'home'"
        Attribute "id"
        Variable "row"
        Method "id"
        Attribute "live"
        Keyword "true"
        Delimiter "}}"
        Delimiter "{%"
        Keyword "endfor"
        Delimiter "%}"
        Comment "{# done #}"
    "#]]
    .assert_eq(&render(
        "<p>{{ loanNumber }}</p>{% for row in rows if row.open %}{{ row.title|upper }}\
         {{ path('home', {id: row.id(), live: true}) }}{% endfor %}{# done #}",
    ));
}
