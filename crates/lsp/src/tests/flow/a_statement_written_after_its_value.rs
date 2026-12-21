//! `$orders.fo|` accepted as `foreach`: the word is what the item replaces, since that is what a
//! client filters by, and the value before it goes in an edit of its own.

use expect_test::expect;
use serde_json::json;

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
    public function print(array $orders): void
    {
        $orders.fore@typed@
    }
}
"#;

#[tokio::test]
async fn the_value_is_taken_away_by_an_edit_beside_the_word() {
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

    let position = server.position("src/Report.php", "typed");
    let response = server
        .request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": server.uri("src/Report.php") },
                "position": position,
            }),
        )
        .await;
    let result = serde_json::to_value(response.result().expect("completion answered"))
        .expect("serialisable");
    let text = server.text("src/Report.php");
    let first = &result["items"][0];

    expect![[r#"
        foreach replaces `fore` with `foreach (\$orders as \$order) {
                    $0
                \}` filter=(label)
        beside it: [{"range":{"start":{"line":7,"character":8},"end":{"line":7,"character":16}},"newText":""}]
    "#]].assert_eq(&format!(
        "{}\nbeside it: {}\n",
        offered(&text, first),
        first["additionalTextEdits"]
    ));
}
