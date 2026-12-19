//! A write into an `@property`, judged against the tag -- and on a model, against its column.
//!
//! A plain class's tag is the only word on what `__set` takes. A model's attributes go through
//! casts and mutators, so only `null` and `false` are judged there, and `null` by the migration:
//! a `NOT NULL` column fails the save, and a nullable one makes the *tag* the mistake, reported
//! once at the tag rather than at every write that is right.

use expect_test::expect;
use phrost_harness::{World, WrittenSchemaRule};
use phrost_model::{
    BuiltinTy,
    schema::{BuilderCall, ColumnChange},
};

use super::diagnostics::{check, check_framework};

fn columns(call: &BuilderCall) -> Vec<ColumnChange> {
    let nullable = call.then.iter().any(|(method, _)| method == "nullable");
    let holds = match call.method.as_str() {
        "integer" => BuiltinTy::Int,
        "string" => BuiltinTy::String,
        _ => return Vec::new(),
    };
    match call.arguments.first().and_then(|written| written.first()) {
        Some(name) => vec![ColumnChange::Defined {
            name: name.clone(),
            holds,
            nullable,
            constrained: false,
        }],
        None => Vec::new(),
    }
}

fn rules(world: &mut World) {
    world
        .contracts_mut()
        .bind_written_schema(WrittenSchemaRule {
            facade: "Orm\\Schema".into(),
            create: vec!["create".into()],
            alter: Vec::new(),
            drop: Vec::new(),
            rename: Vec::new(),
            runs: "up".into(),
            directory: "migrations".into(),
            columns,
            model: "Orm\\Model".into(),
            table_property: "table".into(),
            default_table: |short| format!("{}s", short.to_ascii_lowercase()),
        });
}

const ORM: &str = r#"
//- /vendor/Orm.php
<?php
namespace Orm;

abstract class Model
{
    public function __get(string $key): mixed {}
    public function __set(string $key, mixed $value): void {}
}

final class Schema
{
    public static function create(string $table, \Closure $build): void {}
}

//- /database/migrations/2021_03_04_create_parcels.php
<?php
use Orm\Schema;

return new class {
    public function up(): void
    {
        Schema::create('parcels', function ($table) {
            $table->string('label');
            $table->string('remark')->nullable();
            $table->integer('weight');
        });
    }
};
"#;

const PARCEL: &str = r#"
//- /src/Parcel.php
<?php
namespace Depot;

/**
 * @property string $label
 * @property string $remark
 * @property int $weight
 * @property string $courier
 */
class Parcel extends \Orm\Model
{
    public function setCourierAttribute($value): void {}
}
"#;

#[test]
fn a_model_is_judged_by_its_column_for_null_and_never_by_its_tag_for_a_type() {
    check_framework(
        &[
            ORM,
            PARCEL,
            r#"
//- /src/Intake.php
<?php
namespace Depot;

/** @return string|false */
function encoded(array $data) { return ''; }

function intake(Parcel $parcel, ?string $label, ?string $remark, array $data): void
{
    $parcel->label = $label;
    $parcel->remark = $remark;
    $parcel->weight = '12';
    $parcel->label = encoded($data);
    $parcel->courier = null;
}
"#,
        ]
        .concat(),
        rules,
        expect![[r#"
            9:22-9:28 warning [null-into-not-null-column] this may be null, and the label column of parcels is NOT NULL
            12:22-12:36 warning [doc-property-assignment] Depot\Parcel::$label is documented as string, and this may be false
        "#]],
    );
}

#[test]
fn a_tag_that_never_holds_null_over_a_nullable_column_is_reported_at_the_tag() {
    check_framework(
        &[ORM, PARCEL].concat(),
        rules,
        expect![[r#"
        6:21-6:28 warning [doc-property-omits-null] $remark is documented as string, and the remark column of parcels is nullable
    "#]],
    );
}

#[test]
fn a_plain_class_is_judged_by_its_tag() {
    check(
        r#"
//- /src/Sheet.php
<?php
namespace Depot;

/**
 * @property string $title
 * @property int $rows
 * @property-read string $owner
 */
class Sheet
{
    public function __get(string $name): mixed { return null; }
    public function __set(string $name, mixed $value): void {}
}

//- /src/Fill.php
<?php
namespace Depot;

/** @return string|false */
function encoded(array $data) { return ''; }

function fill(Sheet $sheet, ?string $memo, array $data): void
{
    $sheet->title = $memo;
    $sheet->rows = 'many';
    $sheet->title = encoded($data);
    $sheet->rows = 4;
    $sheet->title = 'Q3';
}
"#,
        expect![[r#"
            9:21-9:26 warning [doc-property-assignment] Depot\Sheet::$title is documented as string, and this is ?string
            10:20-10:26 warning [doc-property-assignment] Depot\Sheet::$rows is documented as int, and this is non-falsy-string
            11:21-11:35 warning [doc-property-assignment] Depot\Sheet::$title is documented as string, and this may be false
        "#]],
    );
}
