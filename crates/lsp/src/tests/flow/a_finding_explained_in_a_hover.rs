//! A hover on a squiggle says what the check behind it is for.

use expect_test::expect;

use crate::tests::Fixture;

const SERVICE: &str = r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}

//- /phrost.toml
[lint]
on = ["no-eval"]

//- /src/Service.php
<?php
namespace App;

class Service
{
    public function run(string $code): void
    {
        $this->@gone@gone();
        @eval@eval($code);
        $this->@fine@run('');
    }
}
"#;

fn shown(response: &lspkit_runtime::protocol::jsonrpc::Response) -> String {
    response
        .result()
        .and_then(|hover| Some(hover["contents"]["value"].as_str()?.to_owned()))
        .unwrap_or_else(|| "(nothing)".to_owned())
}

#[tokio::test]
async fn a_finding_is_explained_where_it_is_reported_and_nowhere_else() {
    let mut fixture = Fixture::new(SERVICE);
    fixture.initialize(false, false).await;
    fixture.initialized().await;
    fixture.open("src/Service.php").await;

    let mut out = String::new();
    for marker in ["gone", "eval", "fine"] {
        let answer = fixture.hover("src/Service.php", marker).await;
        out.push_str(&format!("== {marker}\n{}\n", shown(&answer)));
    }
    expect![[r#"
        == gone
        **`undefined-method`** — A method, property or constant that the class, as far as the index can see it whole, does not have, as in `$repo->fnid()`.
        == eval
        **`no-eval`** — Detects unsafe uses of the `eval` construct. The `eval` construct executes arbitrary code, which can be a major security risk if not used carefully.

        Instead of:

        ```php
        <?php

        eval('echo "Hello, world!";');
        ```

        Write:

        ```php
        <?php

        // Safe alternative to eval
        $result = json_decode($jsonString);
        ```
        == fine
        ```php
        <?php
        namespace App;

        class Service
        {
            public function run(string $code): void
        }
        ```
    "#]].assert_eq(&out);
}

/// The ranges on the screen are about the text before the edit, so nothing is said until the
/// findings for this one are published.
#[tokio::test]
async fn a_buffer_edited_since_is_not_explained_from_where_its_findings_were() {
    let mut fixture = Fixture::new(SERVICE);
    fixture.initialize(false, false).await;
    fixture.initialized().await;
    fixture.open("src/Service.php").await;

    let text = fixture.text("src/Service.php");
    fixture.change("src/Service.php", 2, &text).await;
    let answer = fixture.hover("src/Service.php", "gone").await;
    expect!["(nothing)"].assert_eq(&shown(&answer));
}
