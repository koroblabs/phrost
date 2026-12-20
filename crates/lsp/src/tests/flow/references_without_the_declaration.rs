//! A client asking for the uses alone gets the uses alone.
//!
//! `context.includeDeclaration` is the client's to decide, and the server used to ignore it: a
//! search at a class constant asked without the declaration listed the constant's own line first
//! anyway, in every file the search reached. Asked from the declaration and from a use, because the
//! target is decided from the cursor and both have to arrive at the same list.

use expect_test::expect;
use serde_json::json;

use crate::tests::Fixture;
use crate::tests::flow::render_span;

const PROJECT: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}

//- /src/Tariff.php
<?php
namespace App;

class Tariff
{
    public const BANDS = ['low' => 1, 'high' => 2];

    public function band(string $name): int
    {
        return self::BANDS[$name];
    }
}

//- /src/Invoice.php
<?php
namespace App;

class Invoice
{
    public function bands(): array
    {
        return Tariff::BANDS;
    }
}
"#;

async fn places(line: u32, character: u32, include: bool) -> Vec<String> {
    let mut server = Fixture::new(PROJECT);
    server.initialize(false, false).await;
    server.initialized().await;
    server.open("src/Tariff.php").await;
    let found = server
        .request(
            "textDocument/references",
            json!({
                "textDocument": { "uri": server.uri("src/Tariff.php") },
                "position": { "line": line, "character": character },
                "context": { "includeDeclaration": include },
            }),
        )
        .await;
    let value = serde_json::to_value(found.result().expect("a result")).expect("json");
    let mut out: Vec<String> = value
        .as_array()
        .into_iter()
        .flatten()
        .map(|place| {
            let uri = place["uri"].as_str().unwrap_or("");
            format!(
                "{} {}",
                uri.rsplit('/').next().unwrap_or(uri),
                render_span(&place["range"])
            )
        })
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn the_declaration_is_listed_only_when_asked_for() {
    let rendered = format!(
        "from the declaration, with it: {:?}\nfrom the declaration, without: {:?}\nfrom a use, without: {:?}\n",
        places(5, 18, true).await,
        places(5, 18, false).await,
        places(9, 22, false).await,
    );
    expect![[r#"
        from the declaration, with it: ["Invoice.php 7:23-7:28", "Tariff.php 5:17-5:22", "Tariff.php 9:21-9:26"]
        from the declaration, without: ["Invoice.php 7:23-7:28", "Tariff.php 9:21-9:26"]
        from a use, without: ["Invoice.php 7:23-7:28", "Tariff.php 9:21-9:26"]
    "#]]
    .assert_eq(&rendered);
}
