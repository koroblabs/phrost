//! PHPStan: a tool whose classes and functions live only inside its phar.
//!
//! `phpstan/phpstan` installs `phpstan.phar` and a `bootstrap.php` whose autoloader loads two
//! namespaces out of it, and no directory of the checkout declares either. Two kinds of project
//! code name them. A project's own PHPStan extension implements `PHPStan\Type\DynamicMethodReturnTypeExtension`
//! and takes a `PHPStan\Reflection\MethodReflection`, and every one of those read as an undefined
//! type until the project excluded the directory. And a file of `assertType('int', $x)` written for
//! PHPStan to analyse and never run -- Laravel keeps two thousand of them under `types/` -- calls
//! functions declared in the phar's `src/Testing/functions.php`.

use std::path::Path;

use crate::{FrameworkProvider, rule::PharSource};

#[derive(Debug)]
pub struct PhpStan;

/// The directories `bootstrap.php`'s `PharAutoloader::loadClass` maps: `PHPStan\BetterReflection\`
/// to the bundled better-reflection and every other `PHPStan\` to `src/`. The rest of the archive
/// is PHPStan's own dependencies, renamed under `_PHPStan_<hash>\` -- or, for `PhpParser\` and
/// `PHPStan\PhpDocParser\`, installed in `vendor/` beside it, where a second copy would leave the
/// name claimed twice and resolving to neither.
const PHAR: PharSource = PharSource {
    archive: "vendor/phpstan/phpstan/phpstan.phar",
    directories: &["src/", "vendor/ondrejmirtes/better-reflection/src/"],
};

impl FrameworkProvider for PhpStan {
    fn id(&self) -> &'static str {
        "phpstan"
    }

    /// The installed package, which is where the phar is.
    fn detect(&self, root: &Path) -> bool {
        root.join("vendor/phpstan/phpstan").is_dir()
    }

    fn phar_sources(&self) -> &'static [PharSource] {
        &[PHAR]
    }
}
