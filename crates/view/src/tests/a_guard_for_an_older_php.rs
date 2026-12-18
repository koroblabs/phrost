//! `is_resource()` on a value declared as one of the classes that replaced a resource.
//!
//! `if (is_resource($h)) { curl_close($h); }` is how code that also runs on PHP 7 closes a handle:
//! there `curl_init()` returned a resource, and since 8.0 it returns a `CurlHandle` and the branch
//! never runs. Where a guard contradicts the declaration phrost believes the guard, because a
//! docblock can lie -- but no object is a resource in any version, so here the declaration is the
//! one to believe. WordPress's Requests closed its multi handles this way and every close was
//! reported as handing a resource to a function that takes a `CurlHandle`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn an_object_tested_for_a_resource_is_a_branch_that_never_runs() {
    check_view(
        r#"
//- /stubs/curl.php  stub
<?php
final class CurlHandle {}

//- /src/Closer.php
<?php
namespace App;

class Closer
{
    /** @param resource|\CurlHandle $either */
    public function go(\CurlHandle $handle, $either, \stdClass $object): void
    {
        if (is_resource($handle)) {
            $h@handle@andle;
        }
        if (is_resource($either)) {
            $e@either@ither;
        }
        if (!is_resource($handle)) {
            $s@still@till = $handle;
        }
    }
}
"#,
        &[
            Query::variable_type(
                "a class that replaced a resource: the branch never runs",
                "handle",
            ),
            Query::variable_type("a union with a resource in it keeps the resource", "either"),
            Query::variable_type("the branch that does run keeps the class", "still"),
        ],
        expect![[r#"
            a class that replaced a resource: the branch never runs
            - mixed
            a union with a resource in it keeps the resource
            - resource
            the branch that does run keeps the class
            - CurlHandle
        "#]],
    );
}
