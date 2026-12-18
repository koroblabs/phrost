//! A stored index written while no framework was detected is not reused once one is.
//!
//! A row is what a file says under the rules it was ingested with, and the framework's rules are
//! half of what ingest reads: which calls dispatch a hook, which properties state a table. A cold
//! start with no framework detected -- core's marker file missing, as it is while composer replaces
//! core -- stored every file's dispatches empty, and every start after it detected Drupal, confirmed
//! each file's bytes, and kept the empty rows. On a real checkout the project's own hooks then read
//! as implementing nothing, `invokeAll('...')` and all, until somebody edited every file that
//! dispatched one.

use expect_test::expect;

use crate::tests::Fixture;
use crate::workspace::Workspace;

/// A project dispatching a hook of its own in one module and implementing it in another -- with
/// Drupal's marker file left out, so the first start detects no framework.
const PROJECT: &str = r#"
//- /composer.json
{}
//- /web/core/lib/Drupal/Core/Extension/ModuleHandlerInterface.php
<?php
namespace Drupal\Core\Extension;

interface ModuleHandlerInterface
{
    public function invokeAll(string $hook, array $args = []): array;
}
//- /web/modules/app_core/app_core.info.yml
name: App core
//- /web/modules/app_core/src/Notifier.php
<?php
namespace Drupal\app_core;

use Drupal\Core\Extension\ModuleHandlerInterface;

class Notifier
{
    public function __construct(private ModuleHandlerInterface $moduleHandler) {}

    public function tell(): void
    {
        $this->moduleHandler->invokeAll('app_core_thing_happened');
    }
}
//- /web/modules/app_report/app_report.info.yml
name: App report
//- /web/modules/app_report/app_report.module
<?php

/**
 * Implements hook_app_core_thing_happened().
 */
function app_report_app_core_thing_happened(): void {
}
"#;

#[tokio::test]
async fn hooks_dispatched_by_the_project_still_count_after_a_start_without_the_framework() {
    let cache = tempfile::tempdir().expect("a temporary directory");
    let stubs = phrost_stubs::StubSet::empty();

    let mut server = Fixture::over(PROJECT, Workspace::caching_in(stubs.clone(), cache.path()));
    server.initialize(false, false).await;
    server.initialized().await;
    let without = server.logged_indexing().unwrap_or_default();

    // Core arrives, as it does when composer finishes, and the editor starts the server again.
    server
        .project
        .write_more("//- /web/core/lib/Drupal.php\n<?php class Drupal {}\n");
    server.restart(Workspace::caching_in(stubs, cache.path()));
    server.initialize(false, false).await;
    server.initialized().await;
    let with = server.logged_indexing().unwrap_or_default();

    // The finding first: it is what a person saw, and the log line below says why it is gone.
    expect![[r#"
        []
    "#]]
    .assert_debug_eq(
        &server
            .diagnostics_published()
            .into_iter()
            .filter(|line| line.contains("implementation"))
            .collect::<Vec<_>>(),
    );
    expect!["phrost indexed 2 of 2 discovered files (0 reused from cache, 0 of them without reading, index written), framework none detected"]
        .assert_eq(&without);
    // Nothing reused: every row the first start stored was derived without the rules this one
    // ingests under.
    expect!["phrost indexed 4 of 4 discovered files (0 reused from cache, 0 of them without reading, index written), framework drupal"]
        .assert_eq(&with);
}
