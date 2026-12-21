//! `phrost check --warm` stores what it indexed, so that the next one reuses it.
//!
//! The real binary, because what a stored index is keyed on is the executable: only the server used
//! to write one, and a warm check was a cold one under another name after every update.

use std::{fs, path::Path, process::Command};

use expect_test::expect;

/// What `check` printed, without the line that times it.
fn check(root: &Path, home: &Path, warm: bool) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_phrost"));
    command
        .arg("check")
        .arg(root)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"));
    if warm {
        command.arg("--warm");
    }
    let output = command.output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.starts_with("indexed") || line.starts_with("src/"))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn a_warm_check_reuses_what_the_last_one_stored() {
    let scratch = std::env::temp_dir().join(format!("phrost-check-warm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let (root, home) = (scratch.join("project"), scratch.join("home"));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("composer.json"), "{}").unwrap();
    fs::write(root.join("src/Lamp.php"), "<?php\nfinal class Lamp {}\n").unwrap();
    fs::write(root.join("src/room.php"), "<?php\n(new Lamp())->light();\n").unwrap();

    let mut said = String::new();
    // A cold one stores nothing, so the first warm one after it has nothing to read.
    for warm in [false, true, true] {
        said.push_str(&check(&root, &home, warm));
    }
    // The class changes, and only its file is read again: the call in the other one is right now.
    fs::write(
        root.join("src/Lamp.php"),
        "<?php\nfinal class Lamp { public function light(): void {} }\n",
    )
    .unwrap();
    said.push_str(&check(&root, &home, true));
    said.push_str(&check(&root, &home, true));

    expect![[r#"
        indexed             145 files, cold start
        src/room.php:2:15: error undefined-method: Undefined method Lamp::light()
        indexed             145 files, nothing stored by this build yet: the next --warm reuses this run
        src/room.php:2:15: error undefined-method: Undefined method Lamp::light()
        indexed             145 files, warm start, 145 reused
        src/room.php:2:15: error undefined-method: Undefined method Lamp::light()
        indexed             145 files, warm start, 144 reused
        indexed             145 files, warm start, 145 reused
    "#]].assert_eq(&said);
    let _ = fs::remove_dir_all(&scratch);
}
