//! A class name written once is one reference, whatever else about the declaration is read from it.
//!
//! What a method returns, what a class constructs and what a constant holds are each lowered apart
//! from the body they stand in. Every reader of a file's names reported the repeats as places.

use expect_test::expect;

use super::check_name_refs;

#[test]
fn a_returned_construction_names_its_class_once() {
    check_name_refs(
        r#"
//- /src/a.php
<?php

final class Room
{
    const LAMP = Lamp::Bright;

    public function light()
    {
        return new Lamp(new Bulb());
    }

    public function dark()
    {
        return Lamp::off();
    }
}
"#,
        expect![[r#"
            Lamp  [ClassLike] @ 5:18-5:22
            Lamp  [ClassLike] @ 9:20-9:24
            Bulb  [ClassLike] @ 9:29-9:33
            Lamp  [ClassLike] @ 14:16-14:20
        "#]],
    );
}
