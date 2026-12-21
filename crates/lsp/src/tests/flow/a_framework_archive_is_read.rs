//! The classes a framework ships inside a phar are read, and only the ones its autoloader loads.
//!
//! PHPStan installs `phpstan.phar` and nothing else, so a project's own PHPStan extension read as a
//! file of undefined types. The fixture archive is shaped like PHPStan's and was written by PHP's
//! `Phar` class: its own classes under `src/`, the bundled better-reflection, and a dependency
//! renamed under `_PHPStan_<hash>\`, which stays undefined because nothing outside the tool can
//! name it. A file in the archive holds an undefined variable, and is not reported: what a project
//! reads and does not own is not checked.

use expect_test::expect;

use crate::tests::Fixture;
use crate::workspace::Workspace;

const PROJECT: &str = r#"
//- /composer.json
{}
//- /src/ScalarGetter.php
<?php
namespace App;

use PHPStan\Reflection\MethodReflection;
use PHPStan\Type\DynamicMethodReturnTypeExtension;
use PHPStan\Type\Type;
use function PHPStan\Testing\assertType;

final class ScalarGetter implements DynamicMethodReturnTypeExtension
{
    public function getClass(): string
    {
        return self::class;
    }

    public function isMethodSupported(MethodReflection $methodReflection): bool
    {
        assertType('string', $methodReflection->getName());
        return $methodReflection->reflection()->getShortName() !== '';
    }

    public function getTypeFromMethodCall(MethodReflection $methodReflection): ?Type
    {
        new \_PHPStan_0123abc\Symfony\Component\Console\Application();
        return null;
    }
}
"#;

#[tokio::test]
async fn a_class_inside_phpstans_phar_resolves_and_its_private_copies_do_not() {
    let cache = tempfile::tempdir().expect("a temporary directory");
    let stubs = phrost_stubs::StubSet::empty();
    let mut server = Fixture::over(PROJECT, Workspace::caching_in(stubs, cache.path()));
    let installed = server.project.path("vendor/phpstan/phpstan/phpstan.phar");
    std::fs::create_dir_all(installed.parent().expect("a directory")).expect("writable");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/tests/flow/fixtures/phpstan.phar"),
        &installed,
    )
    .expect("the fixture archive is in the repository");

    server.initialize(false, false).await;
    server.initialized().await;

    expect!["phrost indexed 6 of 6 discovered files (0 reused from cache, 0 of them without reading, index written), framework phpstan"]
        .assert_eq(&server.logged_indexing().unwrap_or_default());
    expect![[r#"
        [
            "ScalarGetter.php:24: undefined-type Undefined type _PHPStan_0123abc\\Symfony\\Component\\Console\\Application",
        ]
    "#]]
    .assert_debug_eq(&server.diagnostics_published());

    // A second start finds the extraction where the first left it, and the rows stored for it.
    server.restart(Workspace::caching_in(
        phrost_stubs::StubSet::empty(),
        cache.path(),
    ));
    server.initialize(false, false).await;
    server.initialized().await;
    expect!["phrost indexed 6 of 6 discovered files (6 reused from cache, 6 of them without reading), framework phpstan"].assert_eq(&server.logged_indexing().unwrap_or_default());
    expect![[r#"
        [
            "ScalarGetter.php:24: undefined-type Undefined type _PHPStan_0123abc\\Symfony\\Component\\Console\\Application",
        ]
    "#]].assert_debug_eq(&server.diagnostics_published());
}
