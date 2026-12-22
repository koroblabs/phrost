//! A method inlined from the menu: the item first, and its edit once it is chosen.

use expect_test::{Expect, expect};
use serde_json::json;

use crate::tests::Fixture;

const FIXTURE: &str = r#"
//- /composer.json
{}
//- /src/Order.php
<?php
namespace App;

class Order
{
    public array $lines = [];

    public function @size@size(): int
    {
        return count($this->lines);
    }

    public function @sign@sign(int $n): string
    {
        if ($n < 0) { return 'minus'; }
        return 'plus';
    }
}
//- /src/use.php
<?php
namespace App;

function read(Order $order, $other): string
{
    $sign = $order->sign($order->size());
    return $sign . $other->size();
}
"#;

async fn check(marker: &str, expect: Expect) {
    let mut server = Fixture::new(FIXTURE);
    let root = server.uri("");
    server
        .request(
            "initialize",
            json!({
                "capabilities": { "textDocument": { "codeAction": {
                    "dataSupport": true,
                    "resolveSupport": { "properties": ["edit"] },
                } } },
                "workspaceFolders": [{ "uri": root.trim_end_matches('/'), "name": "fixture" }],
            }),
        )
        .await;
    server.initialized().await;
    let file = "src/Order.php";
    server.open(file).await;
    let at = server.position(file, marker);
    let response = server
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": server.uri(file) },
                "range": { "start": at, "end": at },
                "context": { "diagnostics": [], "only": ["refactor"] },
            }),
        )
        .await;
    let actions = serde_json::to_value(response.result().expect("a menu")).expect("json");
    let mut out = String::new();
    for action in actions.as_array().expect("a list") {
        if action["kind"] != "refactor.inline" {
            continue;
        }
        out.push_str(&format!("{}\n", action["title"].as_str().unwrap_or("?")));
        let response = server.request("codeAction/resolve", action.clone()).await;
        let Some(resolved) = response.result() else {
            let why = response.error().map_or("?", |error| &error.message);
            out.push_str(&format!("refused: {why}\n"));
            continue;
        };
        let changes = &serde_json::to_value(resolved).expect("json")["edit"]["changes"];
        let mut lines = Vec::new();
        for (uri, edits) in changes.as_object().into_iter().flatten() {
            let file = uri.rsplit('/').next().unwrap_or(uri);
            for edit in edits.as_array().into_iter().flatten() {
                let at = super::render_span(&edit["range"]);
                lines.push(format!("{file} {at} -> {}\n", edit["newText"]));
            }
        }
        lines.sort();
        out.push_str(&lines.concat());
    }
    for params in server.flow.params("window/showMessage") {
        out.push_str(&format!("message: {}\n", params["message"]));
    }
    expect.assert_eq(&out);
}

#[tokio::test]
async fn the_edit_reaches_files_nobody_has_open() {
    check("size", expect![[r#"
        Inline size() everywhere and remove it
        Order.php 7:0-12:0 -> ""
        use.php 5:25-5:39 -> "count($order->lines)"
        message: "1 call to `size()` on a value whose class is not known: check that none meant this one, which is gone. `size()` is declared to return `int` and converted its value to one; written in place, nothing does."
    "#]]).await;
}

#[tokio::test]
async fn a_call_that_cannot_hold_the_body_is_named() {
    check("sign", expect![[r#"
        Inline sign() everywhere and remove it
        refused: use.php:6: It returns from several places, which only a call that is itself returned can hold.
    "#]]).await;
}
