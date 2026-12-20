//! PHPStan: a tool whose type tests call functions that live only inside its phar.
//!
//! A project that vendors PHPStan may keep files of `assertType('int', $x)` for PHPStan to analyse
//! and never run -- Laravel keeps two thousand of them under `types/`. The declarations are in
//! `phpstan.phar`, which is an archive and not a directory, so nothing a walk reads declares them
//! and every call reported `undefined-function`. phrost carries a stub of those few declarations and
//! this provider asks for it only where PHPStan is installed, because anywhere else the functions do
//! not exist and the report is right.

use std::path::Path;

use crate::FrameworkProvider;

#[derive(Debug)]
pub struct PhpStan;

impl FrameworkProvider for PhpStan {
    fn id(&self) -> &'static str {
        "phpstan"
    }

    /// The installed package, which is where the phar is: the functions exist for a project that
    /// has it and for no other.
    fn detect(&self, root: &Path) -> bool {
        root.join("vendor/phpstan/phpstan").is_dir()
    }

    fn bundled_stubs(&self) -> &'static [&'static str] {
        &["phpstan"]
    }
}
