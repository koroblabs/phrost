//! `/**` above a method, as a client meets it: the edit, what the list is filtered by, and a `*`
//! typed anywhere else answered with nothing.

use expect_test::expect;
use serde_json::{Value, json};

use super::an_item_going_on_from_what_was_typed::offered;
use crate::tests::Fixture;

const TYPED: &str = r#"
//- /composer.json
{}

//- /src/Report.php
<?php
namespace App;

class Report
{
    /**@typed@ */
    public function total(int $year): int
    {
        return $year *@product@ 2;
    }
}
"#;

async fn answer(server: &mut Fixture, at: &str) -> Value {
    let position = server.position("src/Report.php", at);
    let response = server
        .request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": server.uri("src/Report.php") },
                "position": position,
                "context": { "triggerKind": 2, "triggerCharacter": "*" },
            }),
        )
        .await;
    serde_json::to_value(response.result().expect("completion answered")).expect("serialisable")
}

#[tokio::test]
async fn the_docblock_is_written_over_the_closing_the_editor_added() {
    let mut server = Fixture::new(TYPED);
    let root = server.project.root().to_path_buf();
    server
        .request(
            "initialize",
            json!({
                "capabilities": {
                    "textDocument": {
                        "completion": { "completionItem": { "snippetSupport": true } },
                    },
                },
                "workspaceFolders": [{ "uri": format!("file://{}", root.display()), "name": "fixture" }],
            }),
        )
        .await;
    server.initialized().await;
    server.open("src/Report.php").await;
    server.settle().await;

    let typed = answer(&mut server, "typed").await;
    let text = server.text("src/Report.php");
    let first = &typed["items"][0];
    let product = answer(&mut server, "product").await;

    expect![[r#"
        /** … */ replaces ` */` with `
             * Totals.$0
             *
             * @param int \$year The year.
             * @return int The int.
             */` filter=(label)
        insertTextMode: 1
        after a multiplication: null
    "#]]
    .assert_eq(&format!(
        "{}\ninsertTextMode: {}\nafter a multiplication: {product}\n",
        offered(&text, first),
        first["insertTextMode"]
    ));
}
