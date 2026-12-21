//! `// phrost: allow <code> -- <reason>` over a check's finding, as the editor is sent it.
//!
//! The marker is read from the text in `phrost-syntax-features`, and what it allows is decided
//! here, over the findings of both engines at once -- so this is where a check's finding is shown
//! to be allowed, and a marker under a lint rule's code shown to be judged on the same list.

use expect_test::expect;
use serde_json::json;

use crate::tests::Fixture;

#[tokio::test]
async fn a_marker_allows_a_checks_finding_and_reports_itself_when_stale() {
    let mut fixture = Fixture::new(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}

//- /src/Repo.php
<?php
namespace App;

class Repo
{
    public function find(int $id): void {}
}

//- /src/Service.php
<?php
namespace App;

class Service
{
    public function run(Repo $repo): void
    {
        // phrost: allow undefined-method -- the method arrives from a plugin at runtime
        $repo->fnid(1);
        $repo->fnid(2);
        // phrost: allow undefined-method -- the call this excused was fixed
        $repo->find(3);
    }
}
"#,
    );
    fixture.initialize(false, false).await;
    fixture.initialized().await;

    fixture.open("src/Service.php").await;

    expect![[r#"
        [
            "Service.php:10: undefined-method Undefined method App\\Repo::fnid()\nService.php:11: unused-allow Nothing in the statement below reports `undefined-method`, so this marker allows nothing there.\nRemove the code from the marker -- the finding it excused is gone, or the code is misspelt or switched off.",
            "Service.php:10: undefined-method Undefined method App\\Repo::fnid()\nService.php:11: unused-allow Nothing in the statement below reports `undefined-method`, so this marker allows nothing there.\nRemove the code from the marker -- the finding it excused is gone, or the code is misspelt or switched off.",
        ]
    "#]]
    .assert_debug_eq(&fixture.diagnostics_published());
}

/// The marker written by the action, asked for with the findings the client was sent.
async fn allowed_at(fixture: &mut Fixture, file: &str, code: &str, line: u32, col: u32) -> String {
    let at = json!({ "line": line, "character": col });
    let range = json!({ "start": at, "end": at });
    let response = fixture
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": fixture.uri(file) },
                "range": range,
                "context": { "diagnostics": [
                    { "range": range, "message": "", "code": code, "source": "phrost" },
                    { "range": range, "message": "", "code": "other", "source": "phpstan" },
                ] },
            }),
        )
        .await;
    let actions = response.result().expect("the menu is answered").clone();
    let mut out = String::new();
    for action in actions.as_array().expect("a menu") {
        let title = action["title"].as_str().expect("a title");
        if !title.starts_with("Allow") {
            continue;
        }
        let edit = &action["edit"]["changes"][fixture.uri(file)][0];
        out.push_str(&format!(
            "{title}: {}:{} {:?}\n",
            edit["range"]["start"]["line"], edit["range"]["start"]["character"], edit["newText"]
        ));
    }
    out
}

#[tokio::test]
async fn the_menu_writes_the_marker_above_the_statement_and_above_its_docblock() {
    let mut fixture = Fixture::new(
        r#"
//- /composer.json
{"autoload": {"psr-4": {"App\\": "src"}}}

//- /src/Service.php
<?php
namespace App;

class Service
{
    /**
     * Runs.
     */
    public function run(int $id): void
    {
        if ($id) {
            $this->gone(
                $id,
            );
        }
    }
}
"#,
    );
    fixture.initialize(false, false).await;
    fixture.initialized().await;
    fixture.open("src/Service.php").await;

    // On a line of a call written over three, on the method's name, and in its docblock.
    let mut out = String::new();
    for (code, line, col) in [
        ("undefined-method", 11, 18),
        ("doc-missing-tags", 8, 21),
        ("doc-param-name", 6, 9),
        ("allow-without-reason", 11, 18),
    ] {
        out.push_str(&allowed_at(&mut fixture, "src/Service.php", code, line, col).await);
    }
    expect![[r#"
        Allow `undefined-method` here: 11:0 String("            // phrost: allow undefined-method -- \n")
        Allow `doc-missing-tags` here: 5:0 String("    // phrost: allow doc-missing-tags -- \n")
        Allow `doc-param-name` here: 5:0 String("    // phrost: allow doc-param-name -- \n")
    "#]].assert_eq(&out);
}
