//! `// phrost: allow <code> -- <reason>` over a check's finding, as the editor is sent it.
//!
//! The marker is read from the text in `phrost-syntax-features`, and what it allows is decided
//! here, over the findings of both engines at once -- so this is where a check's finding is shown
//! to be allowed, and a marker under a lint rule's code shown to be judged on the same list.

use expect_test::expect;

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
