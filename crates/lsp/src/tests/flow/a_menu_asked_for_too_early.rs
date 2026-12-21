//! The menu while the project is still being read: what the file alone settles is on it, and nothing
//! that would be judged against half an index.

use expect_test::expect;
use serde_json::json;

use crate::tests::Fixture;

const FIXTURE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}
//- /src/Home/Lamp.php
<?php
namespace App\Home;

class Lamp {}
//- /src/Room.php
<?php
namespace App;

final class Room
{
    public function light(): object
    {
        return new Lamp(1 + 2);
    }
}
"#;

/// The titles offered over `new Lamp(1 + 2)`, and over the name alone.
async fn offered(server: &mut Fixture) -> String {
    let mut titles = String::new();
    for (from, to) in [(19, 23), (15, 30)] {
        let response = server
            .request(
                "textDocument/codeAction",
                json!({
                    "textDocument": { "uri": server.uri("src/Room.php") },
                    "range": {
                        "start": { "line": 7, "character": from },
                        "end": { "line": 7, "character": to },
                    },
                    "context": { "diagnostics": [] },
                }),
            )
            .await;
        let actions = response.result().expect("the menu is answered").clone();
        for action in actions.as_array().into_iter().flatten() {
            titles.push_str(action["title"].as_str().unwrap_or("?"));
            titles.push('\n');
        }
        titles.push_str("--\n");
    }
    titles
}

/// `App\Home\Lamp` exists and has not been read: offering to create `App\Lamp`, or anything a save
/// would apply, is offering it because the server is not done.
#[tokio::test(start_paused = true)]
async fn repairs_wait_for_the_index_and_refactorings_do_not() {
    let mut server = Fixture::with_silent_client(FIXTURE);
    server.initialize(true, false).await;
    server.open("src/Room.php").await;
    let passes = server.watch_passes();
    server.notify("initialized", json!({})).await;

    expect![[r#"
        Extract $lamp
        --
        Extract $lamp
        Extract method lamp()
        --
    "#]]
    .assert_eq(&offered(&mut server).await);
    server.pass_ends(passes).await;
    expect![[r#"
        Extract $lamp
        Import App\Home\Lamp
        Fix the 1 problem phrost can fix
        --
        Extract $lamp
        Extract method lamp()
        Import App\Home\Lamp
        Fix the 1 problem phrost can fix
        --
    "#]]
    .assert_eq(&offered(&mut server).await);
}
