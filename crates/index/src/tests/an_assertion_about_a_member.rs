//! `@assert` tags about members of `$this`, every one a method wrote, through the cache and back.

use expect_test::expect;

use super::check_index;

#[test]
fn every_member_a_method_asserts_is_stored() {
    check_index(
        r#"
//- /src/Bag.php
<?php
class Bag {
    public ?string $first = null;
    /**
     * @phpstan-assert-if-true null $this->first()
     * @phpstan-assert-if-false !null $this->first
     * @phpstan-assert string $this->last()
     * @phpstan-assert-if-true string $other->first
     */
    public function isEmpty(): bool { return true; }
}
"#,
        expect![[r#"
            state ready
            file src/Bag.php [User]
              class Bag @ 2:7-2:10
              Bag is class
              Bag::property ?string $first  public  @ 3:20-3:26 (full 3:5-3:34)
              Bag::method isEmpty(): bool  public asserts $this->first() is null if true asserts $this->first is not null if false asserts $this->last() is string  @ 10:21-10:28 (full 10:5-10:53)
            catalog
              [class] bag -> src/Bag.php (Bag)
            namespaces
            declared keys
            dispatched keys
        "#]],
    );
}
