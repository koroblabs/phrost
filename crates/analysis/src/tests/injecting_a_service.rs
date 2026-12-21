//! `actions::inject`: a class handed the service it is written against.

use expect_test::{Expect, expect};
use phrost_harness::{World, with_open_scopes};
use phrost_testkit::FixtureSpec;
use phrost_view::IndexView;

/// A framework whose container builds forms through `create()` and services by definition.
const CORE: &str = r#"
//- /vendor/core/Core.php
<?php
namespace Core;

interface ContainerInterface
{
    public function get(string $id): object;
}
interface ContainerInjectionInterface
{
    public static function create(ContainerInterface $container);
}
abstract class FormBase implements ContainerInjectionInterface
{
    public static function create(ContainerInterface $container)
    {
        return new static();
    }
}
interface EntityTypeManagerInterface {}
class EntityTypeManager implements EntityTypeManagerInterface {}
class AccountProxy {}

//- /vendor/core/Kernel.php
<?php
use Core\EntityTypeManagerInterface;

class Kernel
{
    public static function service(string $id): object {}
    public static function entityTypeManager(): EntityTypeManagerInterface {}
    public static function currentUser(): EntityTypeManagerInterface {}
}

//- /src/Till.php
<?php
namespace App;

class Till {}
class Drawer {}
"#;

const DEFINITIONS: &str = "/app.services.yml";

struct Asked<'a> {
    fixture: &'a str,
    services: &'a str,
    style: Option<&'a str>,
}

impl Asked<'_> {
    /// Every injection offered at `@at@`, each with the files it changes as they are afterwards.
    fn offered(&self) -> String {
        let spec = FixtureSpec::parse(&format!("{CORE}{}", self.fixture));
        let mut world = World::build_with(&spec, Self::framework);
        world.set_configuration(DEFINITIONS, self.services, &["App\\Counter"]);
        if let Some(style) = self.style {
            world.set_house_style(style);
        }
        let position = spec.markers().position("at");
        let file = world.file_id(&position.path);
        let read = |other: &crate::OtherFile| match other {
            crate::OtherFile::Indexed(file) => Some(world.text_of(*file).into()),
            crate::OtherFile::Configuration(path) => {
                (path.to_str() == Some(DEFINITIONS)).then(|| self.services.into())
            }
        };

        let rendered = with_open_scopes(&world, Some(file), |open| {
            let view = IndexView::in_file(world.skeleton(), open, file);
            let request = crate::ActionRequest {
                view: &view,
                at: phrost_model::TextRange::empty(position.offset),
                only: &[crate::ActionKind::QuickFix],
                asked: Default::default(),
                other_files: Some(crate::OtherFiles(&read)),
                deliberate: None,
            };
            let mut out = String::new();
            for action in crate::code_actions(&request) {
                if !(action.title.starts_with("Inject") || action.title.starts_with("Use")) {
                    continue;
                }
                out.push_str(&format!("# {}\n", action.title));
                out.push_str(&Self::applied(world.text_of(file), &action.edits));
                for other in &action.elsewhere {
                    out.push_str(&format!("---- {:?}\n", other.file));
                    out.push_str(&Self::applied(self.services, &other.edits));
                }
            }
            match out.is_empty() {
                true => "(nothing offered)\n".to_owned(),
                false => out,
            }
        });
        spec.markers().assert_all_used();
        rendered
    }

    fn framework(world: &mut World) {
        let contracts = world.contracts_mut();
        contracts.add_container_factory("Core\\ContainerInjectionInterface", "create", "get");
        contracts.add_container_catalog("service");
        contracts.add_container_reach("Kernel", false, &[], "the service it asks for");
        contracts.add_container_definitions(phrost_view::DefinitionFileRule {
            in_files: "services.yml".into(),
            class: "class".into(),
            arguments: "arguments".into(),
            automatic: "autowire".into(),
            otherwise: vec!["factory".into(), "parent".into()],
            reference: "@".into(),
        });
        for (id, class) in [
            ("entity_type.manager", "Core\\EntityTypeManager"),
            ("current_user", "Core\\AccountProxy"),
            ("app.till", "App\\Till"),
            ("App\\Drawer", "App\\Drawer"),
            ("app.counter", "App\\Counter"),
        ] {
            contracts.catalog_entry("service", id, Some(class));
        }
        contracts.bind_argument("Kernel", "service", 0, "", "service");
    }

    fn applied(text: &str, edits: &[crate::TextEdit]) -> String {
        let mut edits = edits.to_vec();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start()));
        let mut text = text.to_owned();
        for edit in edits {
            text.replace_range(
                usize::from(edit.range.start())..usize::from(edit.range.end()),
                &edit.text,
            );
        }
        text
    }
}

fn check(fixture: &str, expect: Expect) {
    expect.assert_eq(
        &Asked {
            fixture,
            services: "",
            style: None,
        }
        .offered(),
    );
}

fn check_drupal(fixture: &str, expect: Expect) {
    expect.assert_eq(
        &Asked {
            fixture,
            services: "",
            style: Some("drupal"),
        }
        .offered(),
    );
}

/// The same, for `App\\Counter`, which `services` defines.
fn check_defined(class: &str, services: &str, expect: Expect) {
    expect.assert_eq(
        &Asked {
            fixture: &format!(
                "\n//- /src/Counter.php\n<?php\nnamespace App;\n\nfinal class Counter\n{class}"
            ),
            services,
            style: None,
        }
        .offered(),
    );
}

#[test]
fn a_factory_that_passes_arguments_passes_one_more() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    private readonly Till $till,
                    private readonly EntityTypeManagerInterface $entityTypeManager,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static(
                        $container->get('app.till'),
                        $container->get('entity_type.manager'),
                    );
                }

                public function submit(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn a_list_on_one_line_stays_on_it() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(protected Till $till)
    {
    }

    public static function create(ContainerInterface $c)
    {
        return new self($c->get('app.till'));
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(protected Till $till, protected EntityTypeManagerInterface $entityTypeManager)
                {
                }

                public static function create(ContainerInterface $c)
                {
                    return new self($c->get('app.till'), $c->get('entity_type.manager'));
                }

                public function submit(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn a_constructor_is_written_where_there_is_none() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public static function create(ContainerInterface $container)
    {
        return new static();
    }

    public function submit(): void
    {
        $this->till@at@->open();
    }
}
"#,
        expect![[r#"
            # Inject app.till as $this->till
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    protected Till $till,
                ) {
                }

                public static function create(ContainerInterface $container)
                {
                    return new static($container->get('app.till'));
                }

                public function submit(): void
                {
                    $this->till->open();
                }
            }
        "#]],
    );
}

#[test]
fn a_documented_constructor_documents_the_new_parameter() {
    check_drupal(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    /**
     * Constructs the form.
     *
     * @param \App\Till $till
     *   The till.
     */
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static($container->get('app.till'));
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                /**
                 * Constructs the form.
                 *
                 * @param \App\Till $till
                 *   The till.
                 * @param \Core\EntityTypeManagerInterface $entityTypeManager
                 *   The entity type manager.
                 */
                public function __construct(
                    private readonly Till $till,
                    private readonly EntityTypeManagerInterface $entityTypeManager,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static($container->get('app.till'), $container->get('entity_type.manager'));
                }

                public function submit(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn a_factory_that_fills_the_instance_in_fills_one_more() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    protected Till $till;

    public static function create(ContainerInterface $container)
    {
        $form = parent::create($container);
        $form->till = $container->get('app.till');

        return $form;
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                protected Till $till;

                protected EntityTypeManagerInterface $entityTypeManager;

                public static function create(ContainerInterface $container)
                {
                    $form = parent::create($container);
                    $form->till = $container->get('app.till');

                    $form->entityTypeManager = $container->get('entity_type.manager');
                    return $form;
                }

                public function submit(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn an_inherited_factory_is_overridden() {
    check_drupal(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\FormBase;

class OrderForm extends FormBase {

  /**
   * Submits it.
   */
  public function submit(): void {
    $this->entityType@at@Manager->getStorage('order');
  }

}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase {

              /**
               * The entity type manager.
               */
              protected EntityTypeManagerInterface $entityTypeManager;

              /**
               * {@inheritdoc}
               */
              public static function create(ContainerInterface $container) {
                $instance = parent::create($container);
                $instance->entityTypeManager = $container->get('entity_type.manager');
                return $instance;
              }

              /**
               * Submits it.
               */
              public function submit(): void {
                $this->entityTypeManager->getStorage('order');
              }

            }
        "#]],
    );
}

#[test]
fn a_service_registered_as_its_class_is_fetched_by_the_class() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        $this->dra@at@wer->open();
    }
}
"#,
        expect![[r#"
            # Inject App\Drawer as $this->drawer
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    private readonly Till $till,
                    private readonly Drawer $drawer,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static(
                        $container->get('app.till'),
                        $container->get(Drawer::class),
                    );
                }

                public function submit(): void
                {
                    $this->drawer->open();
                }
            }
        "#]],
    );
}

#[test]
fn a_fetch_becomes_a_property() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Drawer $drawer,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get(Drawer::class),
        );
    }

    public function submit(): void
    {
        \Kernel::ser@at@vice('app.till')->open();
    }
}
"#,
        expect![[r#"
            # Inject app.till as $this->till
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    private readonly Drawer $drawer,
                    private readonly Till $till,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static(
                        $container->get(Drawer::class),
                        $container->get('app.till'),
                    );
                }

                public function submit(): void
                {
                    $this->till->open();
                }
            }
        "#]],
    );
}

#[test]
fn an_accessor_is_the_service_it_is_named_after() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        \Kernel::entityType@at@Manager()->getStorage('order');
    }
}
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\EntityTypeManagerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    private readonly Till $till,
                    private readonly EntityTypeManagerInterface $entityTypeManager,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static(
                        $container->get('app.till'),
                        $container->get('entity_type.manager'),
                    );
                }

                public function submit(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn a_property_that_already_holds_it_is_used() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        \Kernel::ser@at@vice('app.till')->open();
    }
}
"#,
        expect![[r#"
            # Use $this->till
            <?php
            namespace App;

            use Core\ContainerInterface;
            use Core\FormBase;

            class OrderForm extends FormBase
            {
                public function __construct(
                    private readonly Till $till,
                ) {}

                public static function create(ContainerInterface $container): static
                {
                    return new static(
                        $container->get('app.till'),
                    );
                }

                public function submit(): void
                {
                    $this->till->open();
                }
            }
        "#]],
    );
}

/// `current_user` names a service, and not one of the type this declares.
#[test]
fn an_accessor_that_returns_something_else_is_not_the_service() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        \Kernel::current@at@User();
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_write_is_somebody_declaring_it_by_hand() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        $this->entityType@at@Manager = 1;
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_factory_with_two_ways_out_is_left_alone() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public static function create(ContainerInterface $container)
    {
        if ($container->get('app.till')) {
            return new static();
        }
        return new static();
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_constructor_with_an_optional_parameter_is_left_alone() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly ?Till $till = null,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn an_argument_with_a_comment_beside_it_is_left_alone() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till') /* the till */,
        );
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_class_somebody_extends_keeps_its_constructor() {
    check(
        r#"
//- /src/OrderForm.php
<?php
namespace App;

use Core\ContainerInterface;
use Core\FormBase;

class OrderForm extends FormBase
{
    public function __construct(
        private readonly Till $till,
    ) {}

    public static function create(ContainerInterface $container): static
    {
        return new static(
            $container->get('app.till'),
        );
    }

    public function submit(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}

class RushForm extends OrderForm {}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_class_the_container_does_not_build_is_left_alone() {
    check(
        r#"
//- /src/Plain.php
<?php
namespace App;

class Plain
{
    public function run(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_definition_lists_one_more_argument() {
    check_defined(
        r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  app.till:
    class: App\Till
  app.counter:
    class: App\Counter
    arguments: ['@app.till']
    tags: ['counter']
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.till:
                class: App\Till
              app.counter:
                class: App\Counter
                arguments: ['@app.till', '@entity_type.manager']
                tags: ['counter']
        "##]],
    );
}

#[test]
fn a_definition_with_a_line_per_argument_gets_a_line() {
    check_defined(
        r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  app.counter:
    class: 'App\Counter'
    arguments:
      - "@app.till"
    tags:
      - { name: counter }
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.counter:
                class: 'App\Counter'
                arguments:
                  - "@app.till"
                  - "@entity_type.manager"
                tags:
                  - { name: counter }
        "##]],
    );
}

/// A formatter breaks a long list after the key, and a longer one at every item: the next goes the
/// way the last did, and the comma after it stays the file's habit.
#[test]
fn a_bracketed_list_below_its_key_stays_bracketed() {
    let class = r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#;
    check_defined(
        class,
        r#"services:
  app.counter:
    class: App\Counter
    arguments:
      ['@app.till']
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.counter:
                class: App\Counter
                arguments:
                  ['@app.till', '@entity_type.manager']
        "##]],
    );
    check_defined(
        class,
        r#"services:
  app.counter:
    class: App\Counter
    arguments:
      [
        '@app.till',
      ]
    tags: ['counter']
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.counter:
                class: App\Counter
                arguments:
                  [
                    '@app.till',
                    '@entity_type.manager',
                  ]
                tags: ['counter']
        "##]],
    );
    check_defined(
        class,
        r#"services:
  app.counter:
    class: App\Counter
    arguments: [
      '@app.till'
    ]
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.counter:
                class: App\Counter
                arguments: [
                  '@app.till',
                  '@entity_type.manager'
                ]
        "##]],
    );
}

#[test]
fn a_definition_with_no_arguments_gets_the_key() {
    check_defined(
        r#"{
    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  app.counter:
    class: App\Counter
    public: false
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(
                    protected EntityTypeManagerInterface $entityTypeManager,
                ) {
                }

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              app.counter:
                class: App\Counter
                arguments: ['@entity_type.manager']
                public: false
        "##]],
    );
}

#[test]
fn a_service_named_after_its_class_is_a_definition() {
    check_defined(
        r#"{
    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  App\Counter:
  app.counter: '@App\Counter'
"#,
        expect![[r##"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(
                    protected EntityTypeManagerInterface $entityTypeManager,
                ) {
                }

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
            ---- Configuration("/app.services.yml")
            services:
              App\Counter:
                arguments: ['@entity_type.manager']
              app.counter: '@App\Counter'
        "##]],
    );
}

#[test]
fn a_container_that_works_arguments_out_needs_none_listed() {
    check_defined(
        r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  _defaults:
    autowire: true
  App\Counter: ~
  app.counter:
    class: App\Counter
"#,
        expect![[r#"
            # Inject entity_type.manager as $this->entityTypeManager
            <?php
            namespace App;
            use Core\EntityTypeManagerInterface;

            final class Counter
            {
                public function __construct(private readonly Till $till, private readonly EntityTypeManagerInterface $entityTypeManager) {}

                public function open(): void
                {
                    $this->entityTypeManager->getStorage('order');
                }
            }
        "#]],
    );
}

#[test]
fn a_definition_that_lists_another_number_is_left_alone() {
    check_defined(
        r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  app.counter:
    class: App\Counter
    arguments: ['@app.till', '%app.limit%']
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}

#[test]
fn a_definition_built_by_a_factory_is_left_alone() {
    check_defined(
        r#"{
    public function __construct(private readonly Till $till) {}

    public function open(): void
    {
        $this->entityType@at@Manager->getStorage('order');
    }
}
"#,
        r#"services:
  app.counter:
    class: App\Counter
    factory: ['@app.counters', make]
"#,
        expect![[r#"
            (nothing offered)
        "#]],
    );
}
