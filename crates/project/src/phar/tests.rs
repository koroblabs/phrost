//! The two fixtures were written by PHP's own `Phar` class (8.5), so what is read here is the
//! format as PHP writes it rather than as this reader understands it: `plain.phar` with a stub that
//! ends ` ?>\r\n`, archive and entry metadata, a directory entry and a file that is not PHP;
//! `compressed.phar` with one entry stored gzip'd beside one stored plain.

use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

use expect_test::expect;

use super::PharArchive;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/phar/fixtures")
        .join(name)
}

fn listing(root: &Path) -> String {
    let mut files: Vec<String> = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(root).unwrap().display().to_string();
                files.push(relative);
            }
        }
    }
    files.sort();
    files.join("\n")
}

#[test]
fn the_manifest_lists_every_file_and_no_directory() {
    let archive = PharArchive::read(&fixture("plain.phar")).unwrap();
    let names: Vec<&str> = archive
        .entries()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    expect![[r#"
        [
            "src/Type.php",
            "src/Reflection/Method.php",
            "vendor/acme/lib/src/Node.php",
            "vendor/other/Skipped.php",
            "resources/data.txt",
        ]
    "#]]
    .assert_debug_eq(&names);
    let method = &archive.entries()[1];
    expect![[r#"
        <?php
        namespace Tool\Reflection;
        final class Method { public function getName(): string { return ''; } }
    "#]]
    .assert_eq(std::str::from_utf8(archive.contents(method).unwrap()).unwrap());
}

#[test]
fn only_the_php_under_the_wanted_directories_is_written() {
    let cache = tempfile::tempdir().unwrap();
    let extracted = PharArchive::extract(
        &fixture("plain.phar"),
        &["src/", "vendor/acme/lib/src/"],
        cache.path(),
    )
    .unwrap();
    assert!(extracted.skipped.is_empty());
    expect![[r#"
        src/Reflection/Method.php
        src/Type.php
        vendor/acme/lib/src/Node.php"#]]
    .assert_eq(&listing(&extracted.directory));
    assert_eq!(
        fs::read_to_string(extracted.directory.join("src/Type.php")).unwrap(),
        "<?php\nnamespace Tool;\ninterface Type {}\n"
    );
}

/// Sets a directory's time back, which is what a day nobody started on it looks like.
fn age(directory: &Path, by: Duration) {
    fs::File::open(directory)
        .unwrap()
        .set_modified(SystemTime::now() - by)
        .unwrap();
}

#[test]
fn an_extraction_is_reused_until_the_archive_changes() {
    let cache = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let archive = projects.path().join("tool.phar");
    fs::copy(fixture("plain.phar"), &archive).unwrap();

    let first = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    // Something only a reuse keeps.
    fs::write(first.directory.join("marker"), "").unwrap();
    let again = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert_eq!(first.directory, again.directory);
    assert!(again.directory.join("marker").exists());

    // What `composer update` does to it: different bytes, a different size.
    fs::copy(fixture("compressed.phar"), &archive).unwrap();
    let updated = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert_ne!(first.directory, updated.directory);
}

#[test]
fn an_old_version_stays_while_something_started_on_it_recently() {
    let cache = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let archive = projects.path().join("tool.phar");
    fs::copy(fixture("plain.phar"), &archive).unwrap();
    let old = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();

    // An editor started on `old` an hour ago and still reads docblocks out of it, when a `check`
    // runs on the updated checkout.
    age(&old.directory, Duration::from_secs(60 * 60));
    fs::copy(fixture("compressed.phar"), &archive).unwrap();
    let updated = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert!(
        old.directory.join("src/Type.php").is_file(),
        "still being read"
    );

    // A day and more on, nothing has started on it: the next start takes it, even one that only
    // reuses what it finds.
    age(&old.directory, Duration::from_secs(25 * 60 * 60));
    let reused = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert_eq!(reused.directory, updated.directory);
    assert!(!old.directory.exists());
    assert_eq!(fs::read_dir(cache.path()).unwrap().count(), 1);
}

#[test]
fn a_start_on_a_version_marks_it_used() {
    let cache = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let archive = projects.path().join("tool.phar");
    fs::copy(fixture("compressed.phar"), &archive).unwrap();
    let other = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    fs::copy(fixture("plain.phar"), &archive).unwrap();
    let old = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();

    // Untouched for two days, and then a server starts on it again.
    age(&old.directory, Duration::from_secs(48 * 60 * 60));
    PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();

    // A start on the other version prunes -- `fs::copy` keeps the time, so it finds the directory
    // it wrote first -- and the one just started on is not a day idle.
    fs::copy(fixture("compressed.phar"), &archive).unwrap();
    let back = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert_eq!(back.directory, other.directory);
    assert!(old.directory.is_dir());
}

#[test]
fn a_directory_being_written_is_left_and_an_abandoned_one_is_not() {
    let cache = tempfile::tempdir().unwrap();
    let projects = tempfile::tempdir().unwrap();
    let archive = projects.path().join("tool.phar");
    fs::copy(fixture("plain.phar"), &archive).unwrap();
    let first = PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    let name = first.directory.file_name().unwrap().to_str().unwrap();
    let named = name.split('-').next().unwrap();

    // A second server part way through writing the next version, and a third that died doing so.
    let writing = cache
        .path()
        .join(format!("{named}-0000000000000000.partial-1"));
    fs::create_dir_all(writing.join("src")).unwrap();
    let abandoned = cache
        .path()
        .join(format!("{named}-1111111111111111.partial-2"));
    fs::create_dir_all(abandoned.join("src")).unwrap();
    age(&abandoned, Duration::from_secs(25 * 60 * 60));

    fs::copy(fixture("compressed.phar"), &archive).unwrap();
    PharArchive::extract(&archive, &["src/"], cache.path()).unwrap();
    assert!(
        writing.join("src").is_dir(),
        "a directory being written is not taken away"
    );
    assert!(!abandoned.exists(), "an abandoned one is");
}

#[test]
fn a_compressed_entry_is_skipped_and_said() {
    let cache = tempfile::tempdir().unwrap();
    let extracted =
        PharArchive::extract(&fixture("compressed.phar"), &["src/"], cache.path()).unwrap();
    assert_eq!(extracted.skipped, ["src/Packed.php"]);
    expect!["src/Plain.php"].assert_eq(&listing(&extracted.directory));
}

#[test]
fn a_name_that_would_leave_the_directory_is_refused() {
    assert!(PharArchive::safe("src/Type.php").is_some());
    assert!(PharArchive::safe("../outside.php").is_none());
    assert!(PharArchive::safe("src/../../outside.php").is_none());
    assert!(PharArchive::safe("/etc/outside.php").is_none());
}

#[test]
fn a_truncated_archive_is_an_error_and_not_a_short_list() {
    let bytes = fs::read(fixture("plain.phar")).unwrap();
    let error = PharArchive::parse(bytes[..80].to_vec()).err().unwrap();
    expect!["not a phar archive: the manifest ends early"].assert_eq(&error.to_string());
    let error = PharArchive::parse(b"<?php echo 1;".to_vec()).err().unwrap();
    expect!["not a phar archive: no __HALT_COMPILER(); ends a stub"].assert_eq(&error.to_string());
}
