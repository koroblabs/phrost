//! `phrost fix` over a small project on disk, judged by what the files hold afterwards.

use std::path::Path;

use expect_test::{Expect, expect};
use phrost_testkit::MaterializedFixture;

use super::{Options, run};

/// Three files, each calling into the next, and only the last one throws.
///
/// `Controller` owes the tag because `Service` does, and `Service` because `Store` does -- and
/// across files a caller reads what the callee's docblock *says*, so nothing in `Controller` is
/// reported until the other two are fixed.
const CHAIN: &str = r#"
//- /composer.json
{"type": "project", "autoload": {"psr-4": {"App\\": "src/"}}}
//- /src/Controller.php
<?php
namespace App;

class Controller
{
    /**
     * Shows one.
     */
    public function show(Service $service): void
    {
        $service->find();
    }
}
//- /src/Service.php
<?php
namespace App;

class Service
{
    /**
     * Finds one.
     */
    public function find(): void
    {
        (new Store())->load(1);
    }
}
//- /src/Store.php
<?php
namespace App;

class Store
{
    /**
     * Loads one.
     */
    public function load(int $id): void
    {
        throw new \RuntimeException('missing');
    }
}
"#;

fn fix(root: &Path, only: &[&str], dry_run: bool) -> Result<(), String> {
    let only: Vec<String> = only.iter().map(|code| (*code).to_owned()).collect();
    run(Options {
        root: Some(root.to_path_buf()),
        only: &only,
        dry_run,
        jobs: Some(2),
    })
}

/// The docblocks of every file under `src`, in path order.
fn docblocks(root: &Path) -> String {
    let mut files: Vec<_> = std::fs::read_dir(root.join("src"))
        .expect("the fixture has a src")
        .map(|entry| entry.expect("the entry reads").path())
        .collect();
    files.sort();
    let mut out = String::new();
    for path in files {
        out.push_str(&path.file_name().expect("a file").to_string_lossy());
        out.push('\n');
        let text = std::fs::read_to_string(&path).expect("the file reads");
        for line in text.lines().map(str::trim) {
            if line.starts_with("/**") || line.starts_with('*') {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

fn check(only: &[&str], dry_run: bool, expect: Expect) {
    let fixture = MaterializedFixture::parse(CHAIN);
    fix(fixture.root(), only, dry_run).expect("the project is fixed");
    expect.assert_eq(&docblocks(fixture.root()));
}

/// And the `int $id` nobody documented stays that way: only the throws were asked for.
#[test]
fn a_throw_is_documented_through_every_file_that_calls_it() {
    check(
        &["doc-missing-throws"],
        false,
        expect![[r#"
        Controller.php
        /**
        * Shows one.
        * @throws \RuntimeException Thrown when the operation fails.
        */
        Service.php
        /**
        * Finds one.
        * @throws \RuntimeException Thrown when the operation fails.
        */
        Store.php
        /**
        * Loads one.
        * @throws \RuntimeException Thrown when the operation fails.
        */
    "#]],
    );
}

#[test]
fn a_dry_run_writes_nothing() {
    check(
        &["doc-missing-throws"],
        true,
        expect![[r#"
        Controller.php
        /**
        * Shows one.
        */
        Service.php
        /**
        * Finds one.
        */
        Store.php
        /**
        * Loads one.
        */
    "#]],
    );
}

/// `phrost.toml` asks for neither docblock rule, so there is nothing of the project's to fix.
#[test]
fn only_what_the_project_reports_is_fixed() {
    check(
        &[],
        false,
        expect![[r#"
        Controller.php
        /**
        * Shows one.
        */
        Service.php
        /**
        * Finds one.
        */
        Store.php
        /**
        * Loads one.
        */
    "#]],
    );
}

#[test]
fn a_second_run_finds_nothing_left() {
    let fixture = MaterializedFixture::parse(CHAIN);
    let codes = ["doc-missing-throws", "doc-missing-tags"];
    fix(fixture.root(), &codes, false).expect("the project is fixed");
    let once = docblocks(fixture.root());
    fix(fixture.root(), &codes, false).expect("the project is fixed again");
    assert_eq!(once, docblocks(fixture.root()));
}

/// A file in another encoding is left alone byte for byte: read leniently, its `é` would be
/// written back as a replacement character.
#[test]
fn a_file_that_is_not_utf8_is_not_rewritten() {
    let fixture = MaterializedFixture::parse(CHAIN);
    let path = fixture.root().join("src/Store.php");
    let mut bytes = std::fs::read(&path).expect("the file reads");
    bytes.extend_from_slice(b"// caf\xe9\n");
    std::fs::write(&path, &bytes).expect("the file writes");

    fix(fixture.root(), &["doc-missing-throws"], false).expect("the project is fixed");
    assert_eq!(std::fs::read(&path).expect("the file reads"), bytes);
}

#[test]
fn a_code_phrost_does_not_have_is_refused() {
    let fixture = MaterializedFixture::parse(CHAIN);
    expect![[r#"no check called "doc-missing-throw" -- `phrost checks` lists them"#]]
        .assert_eq(&fix(fixture.root(), &["doc-missing-throw"], false).unwrap_err());
}

/// `Store` says its throw is deliberate, so it gets no tag -- and then its callers owe none.
#[test]
fn a_finding_marked_as_deliberate_is_not_fixed() {
    let fixture = MaterializedFixture::parse(&CHAIN.replace(
        "    /**\n     * Loads one.",
        "    // phrost: allow doc-missing-throws -- the handler turns it into a 404\n    /**\n     * Loads one.",
    ));
    fix(fixture.root(), &["doc-missing-throws"], false).expect("the project is fixed");
    expect![[r#"
        Controller.php
        /**
        * Shows one.
        */
        Service.php
        /**
        * Finds one.
        */
        Store.php
        /**
        * Loads one.
        */
    "#]]
    .assert_eq(&docblocks(fixture.root()));
}
