//! A signature changed from the menu: the item first, and its edit once it is chosen.

use expect_test::{Expect, expect};
use serde_json::{Value, json};

use crate::tests::Fixture;

const FIXTURE: &str = r#"
//- /composer.json
{}
//- /src/Store.php
<?php
namespace App;

interface Store
{
    public function find(string $id, bool @fresh@$fresh): string;
    public function drop(string $id, bool @sure@$sure): void;
}
//- /src/FileStore.php
<?php
namespace App;

class FileStore implements Store
{
    public function find(string $id, bool $fresh): string { return $id; }
    public function drop(string $id, bool $sure): void {}
}
//- /src/use.php
<?php
namespace App;

function read(Store $store, $other, array $all): void
{
    $store->find('a', true);
    $other->find('a', true);
    $store->drop(...$all);
}
//- /src/more.php
<?php
namespace App;

function more(Store $store): void
{
    $store->find('a', true, @limit@10);
}
"#;

async fn started(resolves: Value) -> Fixture {
    let mut server = Fixture::new(FIXTURE);
    let root = server.uri("");
    server
        .request(
            "initialize",
            json!({
                "capabilities": { "textDocument": { "codeAction": resolves } },
                "workspaceFolders": [{ "uri": root.trim_end_matches('/'), "name": "fixture" }],
            }),
        )
        .await;
    server.initialized().await;
    server
}

async fn offered(server: &mut Fixture, file: &str, marker: &str) -> Vec<Value> {
    server.open(file).await;
    let at = server.position(file, marker);
    let response = server
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": server.uri(file) },
                "range": { "start": at, "end": at },
                "context": { "diagnostics": [], "only": ["refactor", "quickfix"] },
            }),
        )
        .await;
    let actions = serde_json::to_value(response.result().expect("a menu")).expect("json");
    actions
        .as_array()
        .expect("a list")
        .iter()
        .filter(|action| action.get("data").is_some())
        .cloned()
        .collect()
}

async fn check(file: &str, marker: &str, expect: Expect) {
    let mut server = started(json!({
        "dataSupport": true,
        "resolveSupport": { "properties": ["edit"] },
    }))
    .await;
    let mut out = String::new();
    for action in offered(&mut server, file, marker).await {
        let title = action["title"].as_str().unwrap_or("?").to_owned();
        out.push_str(&format!(
            "{title}, edit: {}\n",
            action.get("edit").is_some()
        ));
        if title.starts_with("Move") {
            continue;
        }
        let response = server.request("codeAction/resolve", action).await;
        match response.result() {
            Some(resolved) => {
                let changes = &serde_json::to_value(resolved).expect("json")["edit"]["changes"];
                let mut lines = Vec::new();
                for (uri, edits) in changes.as_object().into_iter().flatten() {
                    let file = uri.rsplit('/').next().unwrap_or(uri);
                    for edit in edits.as_array().into_iter().flatten() {
                        lines.push(format!(
                            "  {file} {} -> {}\n",
                            super::render_span(&edit["range"]),
                            edit["newText"]
                        ));
                    }
                }
                lines.sort();
                out.push_str(&lines.concat());
            }
            None => out.push_str(&format!(
                "  refused: {}\n",
                response.error().map_or("?", |error| &error.message)
            )),
        }
    }
    for params in server.flow.params("window/showMessage") {
        out.push_str(&format!("message: {}\n", params["message"]));
    }
    expect.assert_eq(&out);
}

#[tokio::test]
async fn the_edit_is_worked_out_when_the_item_is_chosen() {
    check(
        "src/Store.php",
        "fresh",
        expect![[r#"
            Remove parameter $fresh and its arguments, edit: false
              FileStore.php 5:35-5:48 -> ""
              Store.php 5:35-5:48 -> ""
              more.php 5:22-5:28 -> ""
              use.php 5:20-5:26 -> ""
            Move parameter $fresh before $id, edit: false
            message: "1 call to `find()` on a value whose class is not known was left as written."
        "#]],
    )
    .await;
}

#[tokio::test]
async fn a_change_that_cannot_be_made_says_where() {
    check(
        "src/Store.php",
        "sure",
        expect![[r#"
        Remove parameter $sure and its arguments, edit: false
          refused: use.php:8: This call spreads an array over the parameters that change.
        Move parameter $sure before $id, edit: false
    "#]],
    )
    .await;
}

#[tokio::test]
async fn a_client_that_never_asks_for_the_edit_is_not_offered_it() {
    let mut server = started(json!({})).await;
    assert!(
        offered(&mut server, "src/Store.php", "fresh")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_parameter_is_added_from_a_call_to_a_declaration_nobody_has_open() {
    check(
        "src/more.php",
        "limit",
        expect![[r#"
        Add parameter int $arg3 = 10 to find(), edit: false
          FileStore.php 5:48-5:48 -> ", int $arg3 = 10"
          Store.php 5:48-5:48 -> ", int $arg3 = 10"
        Add parameter int $arg3 to find() and pass 10 in every other call, edit: false
          FileStore.php 5:48-5:48 -> ", int $arg3"
          Store.php 5:48-5:48 -> ", int $arg3"
          use.php 5:26-5:26 -> ", 10"
        message: "1 call to `find()` on a value whose class is not known was left as written."
    "#]],
    )
    .await;
}
