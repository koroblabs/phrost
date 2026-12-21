//! `phrost check` runs a lint rule a project names, with no category beside it.
//!
//! The real binary, because the decision is in the command's own loop: it once ran the syntax rules
//! only when some category was asked for, so `on = ["no-eval"]` alone reported nothing while the
//! editor underlined the same line.

use std::{fs, path::PathBuf, process::Command};

use expect_test::expect;

/// A project of one file, in a directory of its own.
fn project(name: &str, settings: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("phrost-check-named-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("composer.json"),
        r#"{"autoload": {"psr-4": {"App\\": "src"}}}"#,
    )
    .unwrap();
    fs::write(root.join("phrost.toml"), settings).unwrap();
    fs::write(
        root.join("src/Runner.php"),
        "<?php\n\nnamespace App;\n\nfinal class Runner\n{\n    public function run(string $code): void\n    {\n        eval($code);\n    }\n}\n",
    )
    .unwrap();
    root
}

/// The findings `check` printed, one per line, without the totals around them.
fn findings(root: &PathBuf) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_phrost"))
        .arg("check")
        .arg(root)
        // Its own home, so the run neither reads nor writes the person's cache.
        .env("HOME", root.join("home"))
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with("src/"))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn a_rule_named_with_no_category_is_reported() {
    let root = project("alone", "[lint]\ncategories = []\non = [\"no-eval\"]\n");
    expect![[r#"
        src/Runner.php:9:9: error no-eval: Unsafe use of `eval` construct.
    "#]]
    .assert_eq(&findings(&root));
    let _ = fs::remove_dir_all(&root);
}

/// The control: nothing named and no category, nothing reported -- so the line above is the name
/// at work and not a default that would have reported it anyway.
#[test]
fn nothing_named_and_no_category_reports_nothing() {
    let root = project("none", "[lint]\ncategories = []\n");
    expect![""].assert_eq(&findings(&root));
    let _ = fs::remove_dir_all(&root);
}
