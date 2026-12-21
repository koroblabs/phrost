//! Doctrine ORM: an entity whose mapped properties the ORM fills.
//!
//! One fact. An entity declares `#[ORM\Column] private int $nid;` with no default and no constructor
//! writing it, because the ORM writes it -- by reflection, on every entity it loads -- and nothing in
//! the class is the write. A check asking which constructor initialises a typed property reports
//! every column of every entity, which is the reason PHPStan's own check is opt-in and why
//! `phpstan-doctrine` tells it otherwise.
//!
//! Attributes only. The older annotation spelling, `@ORM\Column` in a docblock, is not read: an
//! entity mapped that way is still reported.

use std::path::Path;

use crate::FrameworkProvider;

#[derive(Debug)]
pub struct Doctrine;

impl FrameworkProvider for Doctrine {
    fn id(&self) -> &'static str {
        "doctrine"
    }

    /// The installed package: the ORM is a library and nothing in the project's layout says it is
    /// there.
    fn detect(&self, root: &Path) -> bool {
        root.join("vendor/doctrine/orm").is_dir()
    }

    /// Every mapping attribute that goes on a property, by its last segment as lowering compares
    /// them. `Id` and `GeneratedValue` sit beside a `Column` and are listed for an identifier
    /// mapped by them alone; the associations are the other half of what the ORM writes.
    fn filled_by_attributes(&self) -> &'static [&'static str] {
        &[
            "Doctrine\\ORM\\Mapping\\Column",
            "Doctrine\\ORM\\Mapping\\Id",
            "Doctrine\\ORM\\Mapping\\GeneratedValue",
            "Doctrine\\ORM\\Mapping\\Version",
            "Doctrine\\ORM\\Mapping\\Embedded",
            "Doctrine\\ORM\\Mapping\\ManyToOne",
            "Doctrine\\ORM\\Mapping\\OneToOne",
            "Doctrine\\ORM\\Mapping\\OneToMany",
            "Doctrine\\ORM\\Mapping\\ManyToMany",
        ]
    }
}
