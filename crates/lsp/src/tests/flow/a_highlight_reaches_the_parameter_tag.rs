//! A parameter's highlight draws the `@param` tag that names it, as references and rename list it.
//!
//! Highlight is the reference list restricted to the buffer, and the two answer one keystroke
//! apart: a person who sees two marks and asks for references gets three. The tag is neither a read
//! nor a write, so it is drawn as text, beside the parameter's own write and its read.

use expect_test::expect;
use serde_json::json;

use crate::tests::{Fixture, flow::render_span};

#[tokio::test]
async fn a_parameter_is_highlighted_in_its_docblock_too() {
    let mut server = Fixture::started(
        r#"
//- /composer.json
{}

//- /src/Mailer.php
<?php
class Mailer
{
    /**
     * Sends one message.
     *
     * @param string $subject
     *   What the message is about.
     */
    public function send(string $subject): int
    {
        return strlen($sub@used@ject);
    }
}
"#,
        "src/Mailer.php",
    )
    .await;
    server.settle().await;

    let position = server.position("src/Mailer.php", "used");
    let response = server
        .request(
            "textDocument/documentHighlight",
            json!({
                "textDocument": { "uri": server.uri("src/Mailer.php") },
                "position": position,
            }),
        )
        .await;
    let value = serde_json::to_value(response.result().expect("a result")).expect("json");
    let drawn = value
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| format!("{} kind={}", render_span(&entry["range"]), entry["kind"]))
        .collect::<Vec<_>>();
    expect![[r#"
        [
            "6:21-6:29 kind=1",
            "9:32-9:40 kind=3",
            "11:22-11:30 kind=2",
        ]
    "#]]
    .assert_debug_eq(&drawn);
}
