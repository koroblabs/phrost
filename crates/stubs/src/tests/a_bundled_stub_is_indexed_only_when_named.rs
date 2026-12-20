//! That a bundled stub is written with the prelude and indexed only for a project given it.

use crate::StubSet;

#[test]
fn a_bundled_stub_is_indexed_only_when_named_and_only_until_the_next_naming() {
    let cache = tempfile::tempdir().expect("a temporary directory");
    let mut stubs = StubSet::install_in(cache.path()).expect("installs");
    let prelude = stubs.len();
    let phpstan = stubs
        .root()
        .expect("installed")
        .join("bundled")
        .join("phpstan.php");

    assert!(phpstan.is_file(), "written with the prelude, named or not");
    assert!(
        !stubs.files().contains(&phpstan),
        "indexed before anything asked for it"
    );

    stubs.take_bundled(&["phpstan"]);
    assert_eq!(stubs.len(), prelude + 1);
    assert!(stubs.files().contains(&phpstan));

    // A project read again names its stubs again, and one that names none gets none.
    stubs.take_bundled(&[]);
    assert_eq!(stubs.len(), prelude);
    assert!(!stubs.files().contains(&phpstan));

    stubs.take_bundled(&["no-such-stub"]);
    assert_eq!(stubs.len(), prelude);
}
