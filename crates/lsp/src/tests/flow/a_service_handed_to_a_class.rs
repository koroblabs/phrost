//! A service injected into a Drupal service: the class's own file and the module's `services.yml`
//! change in one edit, with the provider's own rules rather than stated ones.

use expect_test::expect;
use serde_json::{Value, json};

use crate::tests::Fixture;

const FIXTURE: &str = r#"
//- /composer.json
{}
//- /web/core/lib/Drupal.php
<?php
class Drupal {}
//- /web/core/core.services.yml
services:
  entity_type.manager:
    class: Drupal\Core\Entity\EntityTypeManager
//- /web/core/lib/Drupal/Core/Entity/EntityTypeManager.php
<?php
namespace Drupal\Core\Entity;

class EntityTypeManager implements EntityTypeManagerInterface {}
//- /web/core/lib/Drupal/Core/Entity/EntityTypeManagerInterface.php
<?php
namespace Drupal\Core\Entity;

interface EntityTypeManagerInterface {}
//- /web/modules/custom/shop/shop.info.yml
name: Shop
//- /web/modules/custom/shop/shop.services.yml
services:
  shop.drawer:
    class: Drupal\shop\Drawer
  shop.till:
    class: Drupal\shop\Till
    arguments:
      - '@shop.drawer'
//- /web/modules/custom/shop/src/Drawer.php
<?php
namespace Drupal\shop;

class Drawer {}
//- /web/modules/custom/shop/src/Till.php
<?php
namespace Drupal\shop;

class Till {

  public function __construct(
    private readonly Drawer $drawer,
  ) {}

  public function open(): void {
    $this->entityTypeManager->getStorage('order');
  }

}
"#;

#[tokio::test]
async fn the_class_and_its_definition_change_together() {
    let mut server = Fixture::new(FIXTURE);
    server.initialize(false, false).await;
    server.initialized().await;
    let path = "web/modules/custom/shop/src/Till.php";
    server.open(path).await;

    let at = json!({ "line": 10, "character": 14 });
    let response = server
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": server.uri(path) },
                "range": { "start": at, "end": at },
                "context": { "diagnostics": [], "only": ["quickfix"] },
            }),
        )
        .await;
    let actions = response.result().expect("the menu is answered");
    let mut rendered = String::new();
    for action in actions.as_array().expect("a menu") {
        rendered.push_str(&format!("{}\n", action["title"].as_str().unwrap_or("?")));
        let changes = action["edit"]["changes"].as_object();
        let mut files: Vec<(&str, &Value)> = changes
            .into_iter()
            .flatten()
            .map(|(uri, edits)| (uri.rsplit('/').next().unwrap_or(uri), edits))
            .collect();
        files.sort_by_key(|(name, _)| *name);
        for (name, edits) in files {
            for edit in edits.as_array().expect("a list of edits") {
                rendered.push_str(&format!(
                    "  {name} {}:{} {:?}\n",
                    edit["range"]["start"]["line"],
                    edit["range"]["start"]["character"],
                    edit["newText"].as_str().unwrap_or("?"),
                ));
            }
        }
    }
    expect![[r#"
        Inject entity_type.manager as $this->entityTypeManager
          Till.php 6:36 "\n    private readonly EntityTypeManagerInterface $entityTypeManager,"
          Till.php 1:22 "\nuse Drupal\\Core\\Entity\\EntityTypeManagerInterface;"
          shop.services.yml 6:22 "\n      - '@entity_type.manager'"
        Add property $entityTypeManager to Till
          Till.php 3:12 "\n  private $entityTypeManager;\n"
    "#]]
    .assert_eq(&rendered);
}
