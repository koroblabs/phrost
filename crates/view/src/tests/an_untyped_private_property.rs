//! What an untyped private property holds, read off every write its class makes.
//!
//! Only the declaring class can write a private property, so the union of its default -- or the
//! `null` an untyped property starts as -- and every value written is the whole of what it can
//! hold. A property written some way the type cannot be read off says nothing, rather than a
//! union missing an operand.

use expect_test::expect;

use super::{Query, check_view};

const LEDGER: &str = r#"
//- /src/Entry.php
<?php
namespace Books;

final class Entry {}

//- /src/Ledger.php
<?php
namespace Books;

class Ledger
{
    private $first;
    private $title = '';
    private $notes;
    private $owner;
    private $pending;
    private $count = 0;
    private $tally = 0;
    protected $shared;
    /** @var string */
    private $written;

    public function __construct(Entry $first, ?Entry $owner = null)
    {
        $this->first = $first;
        $this->owner = $owner;
        $this->shared = $first;
    }

    public function rename($title): void
    {
        $this->title = (string) $title;
    }

    public function note(string $line): void
    {
        $this->notes[] = $line;
    }

    public function queue(): void
    {
        $this->pending = new Entry();
    }

    public function bump(): void
    {
        $this->count = 5;
        $this->tally++;
    }

    public function read(): void
    {
        $f@first@irst = $this->first;
        $t@title@itle = $this->title;
        $n@notes@otes = $this->notes;
        $o@owner@wner = $this->owner;
        $p@pending@ending = $this->pending;
        $c@count@ount = $this->count;
        $t@tally@ally = $this->tally;
        $s@shared@hared = $this->shared;
        $w@written@ritten = $this->written;
    }
}
"#;

#[test]
fn an_untyped_private_property_holds_what_its_class_writes() {
    check_view(
        LEDGER,
        &[
            Query::variable_type("a constructor parameter, written first", "first"),
            Query::variable_type("a cast over a string default", "title"),
            Query::variable_type("an element written, no default", "notes"),
            Query::variable_type("a nullable parameter", "owner"),
            Query::variable_type("written later than the constructor", "pending"),
            Query::variable_type("an int default and an int written", "count"),
            Query::variable_type("incremented: not read", "tally"),
            Query::variable_type("protected: another class may write it", "shared"),
            Query::variable_type("documented: the docblock says", "written"),
        ],
        expect![[r#"
            a constructor parameter, written first
            - Entry
            a cast over a string default
            - string
            an element written, no default
            - ?array
            a nullable parameter
            - ?Entry
            written later than the constructor
            - ?Entry
            an int default and an int written
            - int
            incremented: not read
            - (no type)
            protected: another class may write it
            - (no type)
            documented: the docblock says
            - string
        "#]],
    );
}

/// A write through a name the tree does not hold could be any property, so none is read.
#[test]
fn a_dynamic_write_leaves_every_property_unread() {
    check_view(
        r#"
//- /src/Bag.php
<?php
namespace Books;

final class Bag
{
    private $label = '';

    public function set(string $field, string $value): void
    {
        $this->$field = $value;
    }

    public function read(): void
    {
        $l@label@abel = $this->label;
    }
}
"#,
        &[Query::variable_type("after a dynamic write", "label")],
        expect![[r#"
            after a dynamic write
            - (no type)
        "#]],
    );
}

/// A parameter reassigned before it is written no longer holds what its declaration says.
#[test]
fn a_reassigned_parameter_is_not_read_as_its_declaration() {
    check_view(
        r#"
//- /src/Entry.php
<?php
namespace Books;

final class Entry {}

//- /src/Holder.php
<?php
namespace Books;

final class Holder
{
    private $entry;

    public function keep(Entry $entry): void
    {
        $entry = $entry->replacement();
        $this->entry = $entry;
    }

    public function read(): void
    {
        $e@entry@ntry = $this->entry;
    }
}
"#,
        &[Query::variable_type(
            "after the parameter was replaced",
            "entry",
        )],
        expect![[r#"
            after the parameter was replaced
            - (no type)
        "#]],
    );
}

/// A final class has no subclass, so its protected property is private in all but name.
#[test]
fn a_protected_property_of_a_final_class_is_read_too() {
    check_view(
        r#"
//- /src/Entry.php
<?php
namespace Books;

final class Entry {}

//- /src/Sealed.php
<?php
namespace Books;

final class Sealed
{
    protected $entry;

    public function __construct(Entry $entry)
    {
        $this->entry = $entry;
    }

    public function read(): void
    {
        $e@entry@ntry = $this->entry;
    }
}
"#,
        &[Query::variable_type("protected, in a final class", "entry")],
        expect![[r#"
            protected, in a final class
            - Entry
        "#]],
    );
}
