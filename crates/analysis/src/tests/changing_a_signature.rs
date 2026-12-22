//! `signature_change`: a parameter removed or moved, with every declaration and call it takes.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_model::FileId;
use phrost_model::{PhpVersion, TextRange};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

use crate::{
    ChangePlan, ChangeRefused, OtherFile, OtherFiles, ProjectPlan, SignatureChange, TextEdit,
    signature_changes, undeclared_arguments,
};

fn applied(text: &str, edits: &[TextEdit]) -> String {
    let mut text = text.to_owned();
    let mut edits = edits.to_vec();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
    for edit in edits {
        let range = usize::from(edit.range.start())..usize::from(edit.range.end());
        text.replace_range(range, &edit.text);
    }
    text
}

/// The titles offered at `@at@`.
fn offered(fixture: &str, expect: Expect) {
    expect.assert_eq(&titles(fixture, on_a_parameter));
}

type Offered = Vec<(String, FileId, SignatureChange)>;
type Offering = fn(&IndexView<'_>, TextRange, FileId, &dyn Fn(FileId) -> bool) -> Offered;

pub(super) fn on_a_parameter(
    view: &IndexView<'_>,
    at: TextRange,
    file: FileId,
    is_own: &dyn Fn(FileId) -> bool,
) -> Offered {
    signature_changes(view, at, is_own)
        .into_iter()
        .map(|(title, change)| (title, file, change))
        .collect()
}

pub(super) fn on_a_call(
    view: &IndexView<'_>,
    at: TextRange,
    _: FileId,
    is_own: &dyn Fn(FileId) -> bool,
) -> Offered {
    undeclared_arguments(view, at, is_own)
}

pub(super) fn titles(fixture: &str, offering: Offering) -> String {
    let spec = FixtureSpec::parse(fixture);
    let world = World::build(&spec);
    let at = spec.markers().position("at");
    let file = world.file_id(&at.path);
    let is_own = |file| !world.path_of(file).starts_with("vendor/");
    let titles = with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        offering(&view, TextRange::empty(at.offset), file, &is_own)
            .into_iter()
            .map(|(title, ..)| format!("{title}\n"))
            .collect::<String>()
    });
    spec.markers().assert_all_used();
    titles
}

/// Every file the change titled `title` leaves different, or why it is refused.
fn changed(fixture: &str, title: &str, services: Option<&str>) -> String {
    let php = Some(PhpVersion::PHP_8_0);
    changed_by(on_a_parameter, fixture, title, services, php)
}

pub(super) fn changed_by(
    offering: Offering,
    fixture: &str,
    title: &str,
    services: Option<&str>,
    php: Option<PhpVersion>,
) -> String {
    let spec = FixtureSpec::parse(fixture);
    let mut world = World::build_with(&spec, |world| {
        world
            .contracts_mut()
            .add_container_definitions(phrost_view::DefinitionFileRule {
                in_files: "services.yml".into(),
                class: "class".into(),
                arguments: "arguments".into(),
                automatic: "autowire".into(),
                otherwise: vec!["factory".into(), "parent".into()],
                reference: "@".into(),
            });
    });
    if let Some(php) = php {
        world.set_php_floor(php);
    }
    if let Some(services) = services {
        world.set_configuration("/app.services.yml", services, &["App\\Till"]);
    }
    let at = spec.markers().position("at");
    let file = world.file_id(&at.path);
    let paths: Vec<&str> = spec.files().iter().map(|file| file.path()).collect();

    let is_own = |file| !world.path_of(file).starts_with("vendor/");
    let chosen = std::cell::RefCell::new(None);
    with_open_scopes(&world, Some(file), |open| {
        let view = IndexView::in_file(world.skeleton(), open, file);
        *chosen.borrow_mut() = offering(&view, TextRange::empty(at.offset), file, &is_own)
            .into_iter()
            .find(|(offered, ..)| offered == title);
        String::new()
    });
    spec.markers().assert_all_used();
    let Some((_, declared_in, change)) = chosen.into_inner() else {
        return "(nothing offered)\n".to_owned();
    };
    carried_out(&world, &paths, declared_in, services, |view| {
        ChangePlan::new(view, change.clone(), &is_own)
    })
}

/// Every file a plan made over `declared_in` leaves different, or why it is refused.
pub(super) fn carried_out<P: ProjectPlan>(
    world: &World,
    paths: &[&str],
    declared_in: FileId,
    services: Option<&str>,
    planned: impl Fn(&IndexView<'_>) -> Result<P, ChangeRefused>,
) -> String {
    let refused = |why: ChangeRefused| {
        let place = why.at.map(|(file, range)| match file {
            OtherFile::Indexed(file) => format!(
                "{}: {}\n",
                world.path_of(file),
                &world.text_of(file)[usize::from(range.start())..usize::from(range.end())]
            ),
            OtherFile::Configuration(path) => format!("{}\n", path.display()),
        });
        format!("refused: {}\n{}", why.why, place.unwrap_or_default())
    };
    let over = |file: FileId, asked: &mut dyn FnMut(&IndexView<'_>)| {
        let asked = std::cell::RefCell::new(asked);
        with_open_scopes(world, Some(file), |open| {
            (asked.borrow_mut())(&IndexView::in_file(world.skeleton(), open, file));
            String::new()
        });
    };
    let mut plan = None;
    over(declared_in, &mut |view| plan = Some(planned(view)));
    let plan = match plan.expect("a plan or a refusal") {
        Ok(plan) => plan,
        Err(why) => return refused(why),
    };
    let mut answers = Vec::new();
    for path in paths.iter().filter(|path| path.ends_with(".php")) {
        let file = world.file_id(path);
        let mut answer = Ok(None);
        over(file, &mut |view| {
            answer = match path.starts_with("vendor/") {
                true => Ok(None),
                false => plan.in_file(view),
            };
        });
        match answer {
            Ok(answer) => answers.extend(answer),
            Err(why) => return refused(why),
        }
    }
    for &file in plan.above() {
        let mut answer = Ok(None);
        over(file, &mut |view| answer = plan.in_file_above(view));
        match answer {
            Ok(answer) => answers.extend(answer),
            Err(why) => return refused(why),
        }
    }
    let read = |file: &OtherFile| match file {
        OtherFile::Indexed(_) => None,
        OtherFile::Configuration(_) => services.map(std::sync::Arc::from),
    };
    let change = match plan.finish(answers, OtherFiles(&read)) {
        Ok(change) => change,
        Err(why) => return refused(why),
    };
    let mut out = String::new();
    for edits in &change.files {
        let (path, text) = match &edits.file {
            OtherFile::Indexed(file) => (
                world.path_of(*file).to_owned(),
                world.text_of(*file).to_owned(),
            ),
            file @ OtherFile::Configuration(path) => (
                path.display().to_string(),
                read(file).unwrap_or_default().to_string(),
            ),
        };
        out.push_str(&format!("//- {path}\n{}", applied(&text, &edits.edits)));
    }
    for note in &change.notes {
        out.push_str(&format!("note: {note}\n"));
    }
    out
}

fn check(fixture: &str, title: &str, expect: Expect) {
    expect.assert_eq(&changed(fixture, title, None));
}

/// The change to one class called from one line, for a shape of the call.
fn called(call: &str, title: &str) -> String {
    let fixture = format!(
        "\n//- /src/a.php\n<?php\nclass Label {{\n    public function cut(string $text, int @at@$size = 9, bool $dots = true): string {{ return $text; }}\n}}\nfunction f(Label $l, array $rest, int $n): void {{\n    {call};\n}}\n"
    );
    let out = changed(&fixture, title, None);
    out.lines()
        .find(|line| line.starts_with("    ") && !line.contains("public function"))
        .or_else(|| out.lines().next())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn each_call(calls: &[&str], title: &str, expect: Expect) {
    let out: String = calls
        .iter()
        .map(|call| format!("{call}\n    {}\n", called(call, title)))
        .collect();
    expect.assert_eq(&out);
}

#[test]
fn what_can_be_done_is_said_by_the_signature() {
    offered(
        r#"
//- /src/a.php
<?php
class Label {
    public function cut(string $text, int @at@$size, bool $dots = true): string { return $text; }
}
"#,
        expect![[r#"
            Remove parameter $size and its arguments
            Move parameter $size before $text
        "#]],
    );
}

#[test]
fn a_parameter_the_body_uses_only_moves() {
    offered(
        r#"
//- /src/a.php
<?php
class Label {
    public function cut(string @at@$text, int $size): string { return $text; }
}
"#,
        expect![[r#"
            Move parameter $text after $size
        "#]],
    );
}

#[test]
fn a_parameter_handed_on_is_unused_only_where_the_method_calls_itself() {
    let offers = |handed: &str| {
        let fixture = format!(
            "\n//- /src/a.php\n<?php\nclass Store {{\n    public function load(int $id): int {{ return $id; }}\n}}\nclass Shelf {{\n    private Store $store;\n    private self $next;\n    private $any;\n    public function load(int @at@$id): int {{ return {handed}; }}\n}}\n"
        );
        format!("{handed} => {}\n", titles(&fixture, on_a_parameter).trim())
    };
    let table: String = [
        "$this->load($id)",
        "$this->next->load($id + 1)",
        "$this->store->load($id)",
        "$this->any->load($id)",
        "$this->load(1) + $id",
    ]
    .into_iter()
    .map(offers)
    .collect();
    expect![[r#"
        $this->load($id) => Remove parameter $id and its arguments
        $this->next->load($id + 1) => Remove parameter $id and its arguments
        $this->store->load($id) => 
        $this->any->load($id) => 
        $this->load(1) + $id => 
    "#]]
    .assert_eq(&table);
}

#[test]
fn a_variadic_and_a_magic_method_offer_nothing() {
    offered(
        r#"
//- /src/a.php
<?php
class Label {
    public function __call(string @at@$name, array $arguments): mixed { return 1; }
}
"#,
        expect![[""]],
    );
}

#[test]
fn a_parameter_is_removed_from_the_contract_and_every_call() {
    check(
        r#"
//- /src/Store.php
<?php
namespace App;
interface Store {
    /**
     * Finds one.
     *
     * @param string $id
     *   The id.
     * @param bool $fresh
     *   Whether to skip the cache,
     *   which is slow.
     * @return string
     */
    public function find(string $id, bool @at@$fresh = false): string;
}
//- /src/FileStore.php
<?php
namespace App;
class FileStore implements Store {
    public function find(
        string $id,
        bool $fresh = false,
    ): string {
        return $id;
    }
}
//- /src/CachedStore.php
<?php
namespace App;
class CachedStore extends FileStore {
    /** @param bool $fresh */
    public function find(string $id, bool $fresh = false): string {
        return parent::find($id, $fresh);
    }
}
//- /src/use.php
<?php
namespace App;
function read(Store $store, CachedStore $cached, $unknown, callable $ask): void {
    $store->find('a', true);
    $store->find('a');
    $cached->find($store->find('b', false), fresh: $ask());
    $unknown->find('a', true);
}
"#,
        "Remove parameter $fresh and its arguments",
        expect![[r#"
            //- src/Store.php
            <?php
            namespace App;
            interface Store {
                /**
                 * Finds one.
                 *
                 * @param string $id
                 *   The id.
                 * @return string
                 */
                public function find(string $id): string;
            }
            //- src/FileStore.php
            <?php
            namespace App;
            class FileStore implements Store {
                public function find(
                    string $id,
                ): string {
                    return $id;
                }
            }
            //- src/CachedStore.php
            <?php
            namespace App;
            class CachedStore extends FileStore {
                public function find(string $id): string {
                    return parent::find($id);
                }
            }
            //- src/use.php
            <?php
            namespace App;
            function read(Store $store, CachedStore $cached, $unknown, callable $ask): void {
                $store->find('a');
                $store->find('a');
                $cached->find($store->find('b'));
                $unknown->find('a', true);
            }
            note: 1 call to `find()` on a value whose class is not known was left as written.
            note: 1 removed argument called something: check that nothing relied on the call.
        "#]],
    );
}

#[test]
fn a_call_loses_the_argument_however_it_is_written() {
    each_call(
        &[
            "$l->cut('a', 1)",
            "$l->cut('a', 1, false)",
            "$l->cut('a', dots: false, size: 1)",
            "$l->cut('a', dots: false)",
            "$l->cut($l->cut('a', 2), 1)",
            "$l->cut('a', $l->cut('b', 3))",
            "$l->cut('a', ...$rest)",
            "$l->cut('a', 1, ...$rest)",
            "$l->cut('a', $n++)",
            "$l?->cut('a', 1)",
            "$l->cut(...)",
            "[$l, 'cut']",
        ],
        "Remove parameter $size and its arguments",
        expect![[r#"
            $l->cut('a', 1)
                $l->cut('a');
            $l->cut('a', 1, false)
                $l->cut('a', false);
            $l->cut('a', dots: false, size: 1)
                $l->cut('a', dots: false);
            $l->cut('a', dots: false)
                $l->cut('a', dots: false);
            $l->cut($l->cut('a', 2), 1)
                $l->cut($l->cut('a'));
            $l->cut('a', $l->cut('b', 3))
                $l->cut('a');
            $l->cut('a', ...$rest)
                refused: This call spreads an array over the parameters that change.
            $l->cut('a', 1, ...$rest)
                $l->cut('a', ...$rest);
            $l->cut('a', $n++)
                refused: This argument does more than give a value, and would go with the parameter.
            $l?->cut('a', 1)
                $l?->cut('a');
            $l->cut(...)
                refused: `cut()` is handed over here rather than called, and what calls it then cannot be seen.
            [$l, 'cut']
                refused: `cut()` is handed over here rather than called, and what calls it then cannot be seen.
        "#]],
    );
}

#[test]
fn a_call_has_two_arguments_trade_places() {
    each_call(
        &[
            "$l->cut('a', 1, false)",
            "$l->cut('a', 1)",
            "$l->cut('a')",
            "$l->cut('a', dots: false, size: 1)",
            "$l->cut('a', $l->cut('b', 2, true), $l->cut('c', 3))",
            "$l->cut('a', $n++, $n)",
            "$l->cut('a', 1, ...$rest)",
        ],
        "Move parameter $size after $dots",
        expect![[r#"
            $l->cut('a', 1, false)
                $l->cut('a', false, 1);
            $l->cut('a', 1)
                $l->cut('a', size: 1);
            $l->cut('a')
                $l->cut('a');
            $l->cut('a', dots: false, size: 1)
                $l->cut('a', dots: false, size: 1);
            $l->cut('a', $l->cut('b', 2, true), $l->cut('c', 3))
                $l->cut('a', $l->cut('c', size: 3), $l->cut('b', true, 2));
            $l->cut('a', $n++, $n)
                refused: An argument here writes a variable, and the order they are evaluated in would change.
            $l->cut('a', 1, ...$rest)
                refused: This call spreads an array over the parameters that change.
        "#]],
    );
}

#[test]
fn moving_takes_the_docblock_along() {
    check(
        r#"
//- /src/a.php
<?php
/**
 * @param string $name
 *   What to call it.
 * @param callable(int $name): void $each
 *   Run for each.
 */
function visit(string @at@$name, callable $each): void {
    $each(strlen($name));
}
visit(
    'one', // the first
    fn (int $n) => $n,
);
"#,
        "Move parameter $name after $each",
        expect![[r#"
            //- src/a.php
            <?php
            /**
             * @param callable(int $name): void $each
             *   Run for each.
             * @param string $name
             *   What to call it.
             */
            function visit(callable $each, string $name): void {
                $each(strlen($name));
            }
            visit(
                fn (int $n) => $n,
                'one', // the first
            );
        "#]],
    );
}

#[test]
fn a_dependency_nobody_uses_goes_from_the_constructor_and_its_factory() {
    check(
        r#"
//- /src/Till.php
<?php
namespace App;
class Till {
    /**
     * @param Drawer $drawer
     */
    public function __construct(
        private readonly Drawer @at@$drawer,
        private readonly Clock $clock,
    ) {}
    public static function create(Box $box): static {
        return new static(
            $box->get('drawer'),
            $box->get('clock'),
        );
    }
    public function now(): string { return $this->clock->now(); }
}
class Fast extends Till {}
//- /src/use.php
<?php
namespace App;
function open(Drawer $d, Clock $c): Till { return new Fast($d, $c); }
"#,
        "Remove parameter $drawer and its arguments",
        expect![[r#"
            //- src/Till.php
            <?php
            namespace App;
            class Till {
                public function __construct(
                    private readonly Clock $clock,
                ) {}
                public static function create(Box $box): static {
                    return new static(
                        $box->get('clock'),
                    );
                }
                public function now(): string { return $this->clock->now(); }
            }
            class Fast extends Till {}
            //- src/use.php
            <?php
            namespace App;
            function open(Drawer $d, Clock $c): Till { return new Fast($c); }
            note: 1 removed argument called something: check that nothing relied on the call.
        "#]],
    );
}

#[test]
fn a_property_somebody_reads_keeps_its_parameter() {
    offered(
        r#"
//- /src/Till.php
<?php
class Till {
    public function __construct(private Drawer @at@$drawer) {}
    public function open(): void { $this->drawer->open(); }
}
"#,
        expect![[""]],
    );
}

#[test]
fn one_new_static_cannot_serve_two_constructors() {
    check(
        r#"
//- /src/Till.php
<?php
class Till {
    public function __construct(private Drawer $drawer, int @at@$size) {}
    public static function make(Drawer $d): static { return new static($d, 1); }
    public function open(): void { $this->drawer->open(); }
}
class Fast extends Till {
    public function __construct(Drawer $drawer, int $speed) { parent::__construct($drawer, $speed); }
}
"#,
        "Remove parameter $size and its arguments",
        expect![[r#"
            refused: This `new static(...)` runs the constructor of whichever class it is called on, and they do not all take the same arguments.
            src/Till.php: static
        "#]],
    );
}

#[test]
fn a_factory_inherited_from_a_dependency_is_seen() {
    check(
        r#"
//- /vendor/Base.php
<?php
class Base {
    public static function make(): static { return new static(1, 2); }
}
//- /src/Till.php
<?php
class Till extends Base {
    public function __construct(int $a, int @at@$b) { echo $a; }
}
new Till(1, 2);
"#,
        "Remove parameter $b and its arguments",
        expect![[r#"
            refused: This `new static(...)` runs the constructor of whichever class it is called on, and they do not all take the same arguments.
            vendor/Base.php: static
        "#]],
    );
}

#[test]
fn a_contract_of_a_dependency_stays() {
    offered(
        r#"
//- /vendor/Handler.php
<?php
interface Handler { public function handle(string $a, string $b): void; }
//- /src/Mine.php
<?php
class Mine implements Handler {
    public function handle(string $a, string @at@$b): void {}
}
"#,
        expect![[""]],
    );
}

#[test]
fn an_implementation_is_not_where_its_contract_loses_a_parameter() {
    offered(
        r#"
//- /src/Mine.php
<?php
interface Handler { public function handle(string $a, string $b): void; }
class Mine implements Handler {
    public function handle(string $a, string @at@$b): void {}
}
"#,
        expect![[r#"
            Move parameter $b before $a
        "#]],
    );
}

#[test]
fn a_constructor_an_interface_declares_stays() {
    check(
        r#"
//- /src/Mine.php
<?php
interface Built { public function __construct(Bell @at@$bell); }
class Mine implements Built { public function __construct(Bell $bell) { $bell->ring(); } }
new Mine(new Bell());
"#,
        "Remove parameter $bell and its arguments",
        expect![[r#"
            refused: `Built` declares this constructor for every class below it.
        "#]],
    );
}

#[test]
fn a_parameter_handed_to_the_parents_constructor_is_used() {
    offered(
        r#"
//- /src/Mine.php
<?php
class Base { public function __construct(string $a) { echo $a; } }
class Mine extends Base {
    public function __construct(string @at@$a) { parent::__construct($a); }
}
"#,
        expect![[""]],
    );
}

#[test]
fn a_constructor_only_a_container_runs_changes_where_types_tell() {
    let mut out = String::new();
    for parameter in ["Bell @at@$bell", "?Bell @at@$bell", "string @at@$bell"] {
        let fixture = format!(
            "\n//- /src/Desk.php\n<?php\nclass Desk {{\n    public function __construct(private Clock $clock, {parameter}) {{}}\n    public function now(): string {{ return $this->clock->now(); }}\n}}\n"
        );
        out.push_str(&changed(
            &fixture,
            "Remove parameter $bell and its arguments",
            None,
        ));
    }
    expect![[r#"
        //- src/Desk.php
        <?php
        class Desk {
            public function __construct(private Clock $clock) {}
            public function now(): string { return $this->clock->now(); }
        }
        note: Nothing in this project's code builds `Desk`: fine if a container does, by the types of its parameters, and worth a look if not.
        //- src/Desk.php
        <?php
        class Desk {
            public function __construct(private Clock $clock) {}
            public function now(): string { return $this->clock->now(); }
        }
        note: Nothing in this project's code builds `Desk`: fine if a container does, by the types of its parameters, and worth a look if not.
        refused: Nothing in this project's code calls `__construct()`, so what does call it cannot be seen or changed.
    "#]].assert_eq(&out);
}

#[test]
fn a_method_nothing_calls_is_called_by_somebody_else() {
    check(
        r#"
//- /src/Mine.php
<?php
class Mine {
    public function onSave(string $a, string @at@$b): void {}
}
"#,
        "Remove parameter $b and its arguments",
        expect![[r#"
            refused: Nothing in this project's code calls `onSave()`, so what does call it cannot be seen or changed.
        "#]],
    );
}

#[test]
fn an_attribute_hands_the_method_over() {
    check(
        r#"
//- /src/Mine.php
<?php
class Mine {
    #[Listens('save')]
    public function onSave(string $a, string @at@$b): void {}
    public function run(): void { $this->onSave('a', 'b'); }
}
"#,
        "Remove parameter $b and its arguments",
        expect![[r#"
            refused: `#[Listens]` hands this method to something that calls it.
            src/Mine.php: onSave
        "#]],
    );
}

#[test]
fn an_implementation_that_uses_the_parameter_keeps_it() {
    check(
        r#"
//- /src/Mine.php
<?php
interface Draws { public function draw(int $x, int @at@$y): int; }
class Dot implements Draws { public function draw(int $x, int $y): int { return $y; } }
function f(Draws $d): void { $d->draw(1, 2); }
"#,
        "Remove parameter $y and its arguments",
        expect![[r#"
            refused: `$y` is used here.
            src/Mine.php: $y
        "#]],
    );
}

#[test]
fn a_label_needs_the_declarations_to_agree() {
    check(
        r#"
//- /src/Mine.php
<?php
interface Draws { public function draw(int $x, int @at@$y): int; }
class Dot implements Draws { public function draw(int $x, int $z): int { return 1; } }
function f(Draws $d): void { $d->draw(1, y: 2); }
"#,
        "Remove parameter $y and its arguments",
        expect![[r#"
            refused: A call names this parameter, and one of the declarations calls it something else.
            src/Mine.php: $z
        "#]],
    );
}

#[test]
fn a_result_described_by_the_parameter_keeps_it() {
    check(
        r#"
//- /src/Mine.php
<?php
/** @return ($raw is true ? string : int) */
function read(string $a, bool @at@$raw) { return $a; }
read('a', true);
"#,
        "Remove parameter $raw and its arguments",
        expect![[r#"
            refused: This docblock describes the result by `$raw`.
            src/Mine.php: /** @return ($raw is true ? string : int) */
        "#]],
    );
}

/// The definition of a class whose second argument goes, as it is afterwards.
fn defined(services: &str, title: &str) -> String {
    let fixture = r#"
//- /src/Till.php
<?php
namespace App;
class Till {
    public function __construct(private Drawer $drawer, private Clock @at@$clock, private Bell $bell) {}
    public function open(): void { $this->drawer->open(); $this->bell->ring(); }
}
"#;
    let out = changed(fixture, title, Some(services));
    match out.split_once("//- /app.services.yml\n") {
        Some((_, rest)) => rest.split("//- ").next().unwrap_or_default().to_owned(),
        None => out,
    }
}

#[test]
fn a_service_definition_changes_with_its_constructor() {
    let lists = [
        "['@drawer', '@clock', '@bell']",
        "\n      - '@drawer'\n      # tells the time\n      - '@clock'\n      # rings\n      - '@bell'",
        "\n      [\n        '@drawer',\n        '@clock',\n        '@bell',\n      ]",
        "['@drawer']",
        "\n      $clock: '@clock'",
    ];
    let mut out = String::new();
    for title in [
        "Remove parameter $clock and its arguments",
        "Move parameter $clock after $bell",
    ] {
        out.push_str(&format!("# {title}\n"));
        for list in lists {
            let services =
                format!("services:\n  till:\n    class: App\\Till\n    arguments: {list}\n");
            out.push_str(&defined(&services, title));
        }
    }
    expect![[r#"
        # Remove parameter $clock and its arguments
        services:
          till:
            class: App\Till
            arguments: ['@drawer', '@bell']
        services:
          till:
            class: App\Till
            arguments: 
              - '@drawer'
              # tells the time
              # rings
              - '@bell'
        services:
          till:
            class: App\Till
            arguments: 
              [
                '@drawer',
                '@bell',
              ]
        //- src/Till.php
        <?php
        namespace App;
        class Till {
            public function __construct(private Drawer $drawer, private Bell $bell) {}
            public function open(): void { $this->drawer->open(); $this->bell->ring(); }
        }
        refused: This service's arguments are given in a way that cannot be rewritten.
        /app.services.yml
        # Move parameter $clock after $bell
        services:
          till:
            class: App\Till
            arguments: ['@drawer', '@bell', '@clock']
        services:
          till:
            class: App\Till
            arguments: 
              - '@drawer'
              # tells the time
              - '@bell'
              # rings
              - '@clock'
        services:
          till:
            class: App\Till
            arguments: 
              [
                '@drawer',
                '@bell',
                '@clock',
              ]
        //- src/Till.php
        <?php
        namespace App;
        class Till {
            public function __construct(private Drawer $drawer, private Bell $bell, private Clock $clock) {}
            public function open(): void { $this->drawer->open(); $this->bell->ring(); }
        }
        refused: This service's arguments are given in a way that cannot be rewritten.
        /app.services.yml
    "#]].assert_eq(&out);
}

#[test]
fn the_only_argument_listed_leaves_an_empty_list() {
    let fixture = r#"
//- /src/Till.php
<?php
namespace App;
class Till {
    public function __construct(private Clock @at@$clock) {}
}
"#;
    let mut out = String::new();
    for list in ["['@clock']", "\n      - '@clock'"] {
        let services = format!("services:\n  till:\n    class: App\\Till\n    arguments: {list}\n");
        out.push_str(&changed(
            fixture,
            "Remove parameter $clock and its arguments",
            Some(&services),
        ));
    }
    expect![[r#"
        //- /app.services.yml
        services:
          till:
            class: App\Till
            arguments: []
        //- src/Till.php
        <?php
        namespace App;
        class Till {
            public function __construct() {}
        }
        //- /app.services.yml
        services:
          till:
            class: App\Till
            arguments: []
        //- src/Till.php
        <?php
        namespace App;
        class Till {
            public function __construct() {}
        }
    "#]]
    .assert_eq(&out);
}

#[test]
fn a_call_cannot_be_given_a_label_php_does_not_have() {
    let fixture = r#"
//- /src/a.php
<?php
function cut(int @at@$size = 9, bool $dots = true): void {}
cut(1);
"#;
    expect![[r#"
        refused: This call leaves the second of the two out, and without named arguments (PHP 8.0) it cannot leave out the first.
        src/a.php: cut
    "#]].assert_eq(&changed_by(on_a_parameter, 
        fixture,
        "Move parameter $size after $dots",
        None,
        None,
    ));
}

/// One list of arguments after each of its three has gone, and after the first two trade places.
fn commented(list: &str) -> String {
    let mut out = format!("cut({list});\n");
    for (at, title) in [
        (0, "Remove parameter $a and its arguments"),
        (1, "Remove parameter $b and its arguments"),
        (2, "Remove parameter $c and its arguments"),
        (0, "Move parameter $a after $b"),
        (1, "Move parameter $b after $c"),
    ] {
        let parameters = ["$a", "$b", "$c"]
            .iter()
            .enumerate()
            .map(|(index, name)| match index == at {
                true => format!("int @at@{name}"),
                false => format!("int {name}"),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let fixture = format!(
            "\n//- /src/a.php\n<?php\nfunction cut({parameters}): void {{}}\ncut({list});\n"
        );
        let changed = changed(&fixture, title, None);
        let call = changed.split_once("void {}\n").map_or("", |(_, call)| call);
        out.push_str(&format!("# {title}\n{call}"));
    }
    out
}

#[test]
fn a_comment_goes_with_what_it_is_about() {
    let lists = [
        "\n    1, // one\n    2,\n    3, // three\n",
        "\n    // One.\n    1,\n    // Two.\n    2,\n    3\n",
        "/* a */ 1, /* b */ 2, 3",
        "1, // one\n    2, 3",
    ];
    let out: String = lists.iter().map(|list| commented(list)).collect();
    expect![[r#"
        cut(
            1, // one
            2,
            3, // three
        );
        # Remove parameter $a and its arguments
        cut(
            2,
            3, // three
        );
        # Remove parameter $b and its arguments
        cut(
            1, // one
            3, // three
        );
        # Remove parameter $c and its arguments
        cut(
            1, // one
            2,
        );
        # Move parameter $a after $b
        cut(
            2,
            1, // one
            3, // three
        );
        # Move parameter $b after $c
        cut(
            1, // one
            3, // three
            2,
        );
        cut(
            // One.
            1,
            // Two.
            2,
            3
        );
        # Remove parameter $a and its arguments
        cut(
            // Two.
            2,
            3
        );
        # Remove parameter $b and its arguments
        cut(
            // One.
            1,
            3
        );
        # Remove parameter $c and its arguments
        cut(
            // One.
            1,
            // Two.
            2
        );
        # Move parameter $a after $b
        cut(
            // Two.
            2,
            // One.
            1,
            3
        );
        # Move parameter $b after $c
        cut(
            // One.
            1,
            3,
            // Two.
            2
        );
        cut(/* a */ 1, /* b */ 2, 3);
        # Remove parameter $a and its arguments
        cut(/* b */ 2, 3);
        # Remove parameter $b and its arguments
        cut(/* a */ 1, 3);
        # Remove parameter $c and its arguments
        cut(/* a */ 1, /* b */ 2);
        # Move parameter $a after $b
        cut(/* b */ 2, /* a */ 1, 3);
        # Move parameter $b after $c
        cut(/* a */ 1, 3, /* b */ 2);
        cut(1, // one
            2, 3);
        # Remove parameter $a and its arguments
        cut(2, 3);
        # Remove parameter $b and its arguments
        cut(1, // one
            3);
        # Remove parameter $c and its arguments
        cut(1, // one
            2);
        # Move parameter $a after $b
        cut(2, // one
            1, 3);
        # Move parameter $b after $c
        cut(1, // one
            3, 2);
    "#]]
    .assert_eq(&out);
}

#[test]
fn a_call_by_a_computed_name_is_told_about() {
    check(
        r#"
//- /src/Replaces.php
<?php
trait Replaces
{
    protected function replaceMin(string $text, string @at@$rule) { return $text; }
    protected function replaceMax(string $text) { return $this->replaceMin($text, 'max'); }
}
//- /src/Validator.php
<?php
class Validator
{
    use Replaces;

    public function replaced($rule, $text) { return $this->{'replace' . $rule}($text, $rule); }
}
"#,
        "Remove parameter $rule and its arguments",
        expect![[r#"
            //- src/Replaces.php
            <?php
            trait Replaces
            {
                protected function replaceMin(string $text) { return $text; }
                protected function replaceMax(string $text) { return $this->replaceMin($text); }
            }
            note: Its class calls a method by a name it works out as it runs: check that it is never `replaceMin`.
        "#]],
    );
}
