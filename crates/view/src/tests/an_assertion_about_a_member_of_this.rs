//! `@phpstan-assert-if-true !null $this->cacheDirectory`: a method's tag about a member of its own
//! receiver, read where a guard calls the method on what the member is reached through. PHPUnit's
//! configuration writes one per `has...()` method, Doctrine's lexer one on `moveNext()`, and
//! Laravel's collections four on `isEmpty()`.

use expect_test::expect;

use super::{Query, check_view};

#[test]
fn a_method_asserting_a_member_narrows_it_in_the_branch_it_names() {
    check_view(
        r#"
//- /src/a.php
<?php
class Failure {}
class Config {
    public ?string $cache = null;
    public ?Failure $failure = null;
    /** @phpstan-assert-if-true !null $this->cache */
    public function hasCache(): bool { return $this->cache !== null; }
    /**
     * @psalm-assert-if-true Failure $this->getFailure()
     * @psalm-assert-if-false null $this->failure
     */
    public function failed(): bool { return $this->failure !== null; }
    public function getFailure(): ?Failure { return $this->failure; }
    public function plain(): bool { return true; }
    public function inside(): void {
        if ($this->hasCache()) {
            $x@inside@ = $this->cache;
        }
    }
}
function example(Config $c): void {
    if ($c->hasCache()) {
        $x@property@ = $c->cache;
    }
    if (!$c->hasCache()) {
        $x@other@ = $c->cache;
    }
    if ($c->failed()) {
        $x@method@ = $c->getFailure();
    }
    if (!$c->failed()) {
        $x@if_false@ = $c->failure;
    }
    if ($c->plain()) {
        $x@untagged@ = $c->cache;
    }
}
function leaving(Config $c): void {
    if (!$c->hasCache()) {
        return;
    }
    $x@leaving@ = $c->cache;
}
"#,
        &[
            Query::variable_type("a property, inside the branch", "property"),
            Query::variable_type("the branch the tag does not name", "other"),
            Query::variable_type("a method's answer", "method"),
            Query::variable_type("an -if-false tag past a negation", "if_false"),
            Query::variable_type("a method with no tag", "untagged"),
            Query::variable_type("past a guard that leaves", "leaving"),
            Query::variable_type("on $this, inside the class", "inside"),
        ],
        expect![[r#"
            a property, inside the branch
            - string
            the branch the tag does not name
            - ?string
            a method's answer
            - Failure
            an -if-false tag past a negation
            - null
            a method with no tag
            - ?string
            past a guard that leaves
            - string
            on $this, inside the class
            - string
        "#]],
    );
}

#[test]
fn a_get_hook_asserting_a_member_narrows_it_where_the_property_is_tested() {
    check_view(
        r#"
//- /src/a.php
<?php
final class Sponsor {
    public ?string $name = null;
    public bool $sponsored {
        /** @phpstan-assert-if-true !null $this->name */
        get => $this->name !== null;
    }
    public bool $plain {
        get => true;
    }
}
function example(Sponsor $s): void {
    if ($s->sponsored) {
        $x@hooked@ = $s->name;
    }
    if (!$s->sponsored) {
        $x@negated@ = $s->name;
    }
    if ($s->plain) {
        $x@untagged@ = $s->name;
    }
}
"#,
        &[
            Query::variable_type("a tested property whose hook asserts", "hooked"),
            Query::variable_type("the branch the tag does not name", "negated"),
            Query::variable_type("a hook with no tag", "untagged"),
        ],
        expect![[r#"
            a tested property whose hook asserts
            - string
            the branch the tag does not name
            - ?string
            a hook with no tag
            - ?string
        "#]],
    );
}

#[test]
fn a_tag_naming_a_template_means_what_the_receiver_supplied() {
    check_view(
        r#"
//- /src/a.php
<?php
class User {}
/**
 * @template TKey of array-key
 * @template TValue
 */
class Items {
    /** @return TValue|null */
    public function first(): mixed { return null; }
    /**
     * @phpstan-assert-if-true TValue $this->first()
     * @phpstan-assert-if-false null $this->first()
     */
    public function isNotEmpty(): bool { return true; }
}
/** @param Items<int, User> $users */
function example(Items $users): void {
    if ($users->isNotEmpty()) {
        $x@supplied@ = $users->first();
    }
    if (!$users->isNotEmpty()) {
        $x@empty@ = $users->first();
    }
    $x@unguarded@ = $users->first();
}
class Box {
    public ?User $item = null;
    /** @phpstan-assert-if-true !null $this->item */
    public function has(): bool { return true; }
}
function shadowed(Box $box): void {
    if (!$box->has()) {
        return;
    }
    $f = function (Box $box) {
        $x@shadowed@ = $box->item;
    };
    $g = function () use ($box) {
        $x@captured@ = $box->item;
    };
}
"#,
        &[
            Query::variable_type("the template the receiver supplied", "supplied"),
            Query::variable_type("the other branch", "empty"),
            Query::variable_type("no guard", "unguarded"),
            Query::variable_type("a closure parameter of the same name", "shadowed"),
            Query::variable_type("a closure capturing the guarded value", "captured"),
        ],
        expect![[r#"
            the template the receiver supplied
            - User
            the other branch
            - null
            no guard
            - ?User
            a closure parameter of the same name
            - ?User
            a closure capturing the guarded value
            - User
        "#]],
    );
}
