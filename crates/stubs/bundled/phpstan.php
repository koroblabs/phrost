<?php

// The functions PHPStan's own type tests call, which exist only inside `phpstan.phar`.
//
// A project that vendors PHPStan writes files of `assertType('int', $x)` for PHPStan to analyse and
// never runs them, and the declarations live in the phar's `src/Testing/functions.php`, which no
// walk of the checkout can read. Declared here with the signatures that file gives (PHPStan 2.x,
// MIT), and indexed only for a project with `vendor/phpstan/phpstan` installed -- anywhere else no
// such function exists and a call to one is the error it reads as.

namespace PHPStan {
    /**
     * Yes, no or maybe: the answer PHPStan gives to whether something holds.
     */
    final class TrinaryLogic
    {
        public static function createYes(): self {}

        public static function createNo(): self {}

        public static function createMaybe(): self {}
    }
}

namespace PHPStan\Testing {
    use PHPStan\TrinaryLogic;

    /**
     * Asserts the static type of a value.
     *
     * @phpstan-pure
     * @param mixed $value
     * @return mixed
     *
     * @throws void
     */
    function assertType(string $type, $value) {}

    /**
     * Asserts the static type of a value.
     *
     * The difference from assertType() is that it doesn't resolve
     * method/function parameter phpDocs.
     *
     * @phpstan-pure
     * @param mixed $value
     * @return mixed
     *
     * @throws void
     */
    function assertNativeType(string $type, $value) {}

    /**
     * Asserts a super type of a value.
     *
     * @phpstan-pure
     * @param mixed $value
     * @return mixed
     *
     * @throws void
     */
    function assertSuperType(string $superType, $value) {}

    /**
     * Asserts whether a variable is defined.
     *
     * @phpstan-pure
     * @param mixed $variable
     * @return mixed
     *
     * @throws void
     */
    function assertVariableCertainty(TrinaryLogic $certainty, $variable) {}
}
