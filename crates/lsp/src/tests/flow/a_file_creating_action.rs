//! An action that creates a file, sent to a client that can apply it and held back from one that
//! cannot.

use expect_test::{Expect, expect};
use serde_json::{Value, json};

use crate::tests::Fixture;

/// The menu at the class's name, for a client declaring `workspace_edit`.
async fn check(workspace_edit: Value, expect: Expect) {
    let mut fixture = Fixture::new(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}

//- /src/Repo.php
<?php
namespace App;

class Repo
{
    public function find(): void {}
}
"#,
    );
    let root = fixture.project.root().to_path_buf();
    fixture
        .request(
            "initialize",
            json!({
                "capabilities": { "workspace": { "workspaceEdit": workspace_edit } },
                "workspaceFolders": [{
                    "uri": format!("file://{}", root.display()),
                    "name": "fixture",
                }],
            }),
        )
        .await;
    fixture.initialized().await;
    fixture.open("src/Repo.php").await;

    let at = json!({ "line": 3, "character": 7 });
    let uri = fixture.uri("src/Repo.php");
    let response = fixture
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": { "start": at, "end": at },
                "context": { "diagnostics": [] },
            }),
        )
        .await;
    let actions = response.result().expect("the menu is answered");
    let creating: Vec<&Value> = actions
        .as_array()
        .expect("a menu")
        .iter()
        .filter(|action| {
            action["title"]
                .as_str()
                .is_some_and(|title| title.starts_with("Extract an interface"))
        })
        .collect();
    let file = fixture.uri("src/Repo.php").to_string();
    let rendered = serde_json::to_string_pretty(&creating)
        .expect("the answer serializes")
        .replace(file.trim_end_matches("/src/Repo.php"), "file://<root>");
    expect.assert_eq(&format!("{rendered}\n"));
}

#[tokio::test]
async fn a_client_that_creates_files_is_sent_the_file_and_the_edit() {
    check(
        json!({ "documentChanges": true, "resourceOperations": ["create"] }),
        expect![[r#"
            [
              {
                "title": "Extract an interface from Repo",
                "kind": "refactor",
                "edit": {
                  "documentChanges": [
                    {
                      "kind": "create",
                      "uri": "file://<root>/src/RepoInterface.php",
                      "options": {
                        "overwrite": false,
                        "ignoreIfExists": false
                      }
                    },
                    {
                      "textDocument": {
                        "uri": "file://<root>/src/RepoInterface.php",
                        "version": null
                      },
                      "edits": [
                        {
                          "range": {
                            "start": {
                              "line": 0,
                              "character": 0
                            },
                            "end": {
                              "line": 0,
                              "character": 0
                            }
                          },
                          "newText": "<?php\n\nnamespace App;\n\ninterface RepoInterface\n{\n    public function find(): void;\n}\n"
                        }
                      ]
                    },
                    {
                      "textDocument": {
                        "uri": "file://<root>/src/Repo.php",
                        "version": null
                      },
                      "edits": [
                        {
                          "range": {
                            "start": {
                              "line": 3,
                              "character": 10
                            },
                            "end": {
                              "line": 3,
                              "character": 10
                            }
                          },
                          "newText": " implements RepoInterface"
                        }
                      ]
                    }
                  ]
                },
                "isPreferred": false
              }
            ]
        "#]],
    )
    .await;
}

#[tokio::test]
async fn a_client_that_creates_no_files_is_not_offered_the_action() {
    check(
        json!({ "documentChanges": true, "resourceOperations": ["rename"] }),
        expect![[r#"
            []
        "#]],
    )
    .await;
}
