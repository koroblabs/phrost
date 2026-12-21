use std::{path::Path, sync::Arc};

use super::*;

#[test]
fn a_contract_is_found_by_the_method_name_as_php_compares_it() {
    let mut contracts = ReturnContracts::default();
    contracts.add_unproduced("A\\Connection", "query", BuiltinTy::Null, None, None);

    assert_eq!(
        contracts
            .unproduced_declarers("QUERY", BuiltinTy::Null)
            .collect::<Vec<_>>(),
        ["A\\Connection"]
    );
    assert!(
        contracts
            .unproduced_declarers("execute", BuiltinTy::Null)
            .next()
            .is_none()
    );
}

#[test]
fn a_bound_argument_names_a_class_through_its_catalog() {
    let mut contracts = ReturnContracts::default();
    contracts.bind_argument("A\\Container", "get", 0, "", "service");
    contracts.catalog_entry("service", "app.manager", Some("App\\Manager"));

    assert_eq!(
        contracts.argument_bindings("GET"),
        [ArgumentBinding {
            class: "A\\Container".into(),
            at: 0,
            suffix: "".into(),
            catalog: "service".into(),
            asks: false,
        }]
    );
    assert_eq!(
        contracts.catalog_class("service", "app.manager"),
        Some("App\\Manager")
    );
    // Case-sensitively: a container does not answer for an id nobody registered.
    assert_eq!(contracts.catalog_class("service", "App.Manager"), None);
    assert_eq!(contracts.catalog_class("entity", "app.manager"), None);
}

#[test]
fn a_forwarded_binding_is_found_by_the_method_and_names_the_call_before_it() {
    let mut contracts = ReturnContracts::default();
    contracts.forward_argument(
        "A\\Storage",
        "load",
        "getStorage",
        "entity",
        Forwarded::Instance,
    );
    contracts.catalog_entry("entity", "node", Some("App\\Node"));

    assert_eq!(
        contracts.forwarded_bindings("LOAD"),
        [ForwardedBinding {
            class: "A\\Storage".into(),
            through: "getStorage".into(),
            catalog: "entity".into(),
            yields: Forwarded::Instance,
        }]
    );
    // Not confused with the same-call kind, which is a different question at a different place.
    assert!(contracts.argument_bindings("load").is_empty());
    assert!(contracts.forwarded_bindings("create").is_empty());
}

#[test]
fn a_key_can_name_a_place_instead_of_a_class() {
    let mut contracts = ReturnContracts::default();
    contracts.catalog_entry("service", "app.manager", Some("App\\Manager"));
    contracts.catalog_place(
        "route",
        "app.edit",
        Place {
            path: Arc::from(Path::new("/p/app.routing.yml")),
            line: 12,
            character: 0,
            detail: "/app/{id}/edit".into(),
        },
    );

    // A place names no class, so nothing that asks for one is affected: a call bound to the
    // route catalog keeps whatever type its declaration gave it.
    assert_eq!(contracts.catalog_class("route", "app.edit"), None);
    assert_eq!(
        contracts
            .catalog_placed_at("route", "app.edit")
            .map(|place| place.line),
        Some(12)
    );
    // And a class-valued key is not a place, so a jump asks the other question and gets nothing.
    assert!(
        contracts
            .catalog_placed_at("service", "app.manager")
            .is_none()
    );

    // One list and one description, whichever kind the key is: that is what a completion needs.
    assert_eq!(contracts.catalog_keys("route", "app.", 10), ["app.edit"]);
    assert_eq!(
        contracts.catalog_detail("route", "app.edit"),
        Some("/app/{id}/edit")
    );
    assert_eq!(
        contracts.catalog_detail("service", "app.manager"),
        Some("App\\Manager")
    );
    assert_eq!(contracts.catalog_sizes(), [("route", 1), ("service", 1)]);
}

#[test]
fn a_later_definition_of_a_key_replaces_an_earlier_one() {
    let mut contracts = ReturnContracts::default();
    contracts.catalog_entry("service", "messenger", Some("Core\\Messenger"));
    contracts.catalog_entry("service", "messenger", Some("Mine\\Messenger"));

    assert_eq!(
        contracts.catalog_class("service", "messenger"),
        Some("Mine\\Messenger"),
        "a module that redefines a core id replaces it"
    );
    assert_eq!(contracts.catalog_sizes(), [("service", 1)]);
}

#[test]
fn a_declared_key_names_the_class_that_claimed_it() {
    let mut contracts = ReturnContracts::default();
    contracts.name_keys_with("ContentEntityType", "id", "entity");
    let file = FileId::from_raw(3);

    let mut interner = phrost_model::Interner::new();
    let id = AttributeArgument::Named(interner.name("id"));
    assert_eq!(
        contracts.catalog_of_attribute("ContentEntityType", &id),
        Some("entity")
    );
    // Written fully qualified, which is legal and appears in real code.
    assert_eq!(
        contracts.catalog_of_attribute("Drupal\\Core\\Entity\\Attribute\\ContentEntityType", &id),
        Some("entity")
    );
    assert_eq!(
        contracts.catalog_of_attribute(
            "ContentEntityType",
            &AttributeArgument::Named(interner.name("label"))
        ),
        None
    );
    assert_eq!(contracts.catalog_of_attribute("Block", &id), None);
    // A rule on a *name* must not answer for a literal the call wrote without one, or an
    // attribute whose first argument is anything else would claim keys nobody declared.
    assert_eq!(
        contracts.catalog_of_attribute("ContentEntityType", &AttributeArgument::At(0)),
        None
    );

    contracts.claim_key(file, "entity", "node", "Drupal\\node\\Entity\\Node");
    assert_eq!(
        contracts.catalog_class("entity", "node"),
        Some("Drupal\\node\\Entity\\Node")
    );
    assert_eq!(contracts.catalog_keys("entity", "", 10), ["node"]);

    contracts.withdraw_key(file, "entity", "node");
    assert_eq!(contracts.catalog_class("entity", "node"), None);
    assert!(contracts.catalog_keys("entity", "", 10).is_empty());
}

#[test]
fn an_array_key_is_bound_exactly_and_not_the_way_a_method_name_is() {
    // Every other table here folds case, because PHP compares a method name that way. An array
    // key is not a method name: PHP compares it byte for byte, so folding would answer for a
    // slot the runtime never reads.
    let mut contracts = ReturnContracts::default();
    assert!(!contracts.binds_any_array_key());

    contracts.bind_array_key("#type", "element");
    // Twice, because two providers naming the same key must not double the list.
    contracts.bind_array_key("#type", "element");

    assert!(contracts.binds_any_array_key());
    assert_eq!(contracts.array_key_catalogs("#type"), ["element".into()]);
    assert!(contracts.array_key_catalogs("#Type").is_empty());
    assert!(contracts.array_key_catalogs("type").is_empty());
    assert!(contracts.array_key_catalogs("#title").is_empty());
    // Not confused with a method binding, which reads a call's argument rather than a slot.
    assert!(contracts.argument_bindings("#type").is_empty());
}

#[test]
fn a_key_two_declarations_claim_names_nothing() {
    // Naming one of them would mean ranking, and every ranking the index could do depends on
    // discovery order -- which is the invariant the whole project is checked against. Two
    // classes claiming one entity type id is fatal in the framework anyway, so this only arises
    // in code that does not run.
    let mut contracts = ReturnContracts::default();
    contracts.claim_key(FileId::from_raw(1), "entity", "node", "A\\Node");
    contracts.claim_key(FileId::from_raw(2), "entity", "node", "B\\Node");
    assert_eq!(contracts.catalog_class("entity", "node"), None);

    // The key is still offered, because it exists -- what is missing is the class, not the id.
    assert_eq!(contracts.catalog_keys("entity", "", 10), ["node"]);

    // And withdrawing one leaves the other answering.
    contracts.withdraw_key(FileId::from_raw(2), "entity", "node");
    assert_eq!(contracts.catalog_class("entity", "node"), Some("A\\Node"));
}

#[test]
fn configuration_and_declarations_share_one_lookup() {
    let mut contracts = ReturnContracts::default();
    contracts.catalog_entry("service", "app.manager", Some("App\\Manager"));
    contracts.claim_key(FileId::from_raw(1), "entity", "node", "App\\Node");

    assert_eq!(
        contracts.catalog_class("service", "app.manager"),
        Some("App\\Manager")
    );
    assert_eq!(contracts.catalog_class("entity", "node"), Some("App\\Node"));
    assert_eq!(contracts.catalog_sizes(), [("entity", 1), ("service", 1)]);
    assert_eq!(
        contracts.declared_keys(),
        [("entity", "node", vec!["App\\Node"])]
    );
}

#[test]
fn prose_is_matched_without_landing_inside_a_character() {
    // An em dash in a docblock panicked the checker: the prefix was compared by slicing the prose
    // to the prefix's length, and that length can fall in the middle of a character.
    let mut contracts = ReturnContracts::default();
    contracts.add_documented_elsewhere("Implements", "hook_", Some("extension"), Some("hook"));
    // Twice, because two providers detecting the same framework must not double the list.
    contracts.add_documented_elsewhere("Implements", "hook_", Some("extension"), Some("hook"));
    assert_eq!(contracts.documentation_conventions().len(), 1);

    assert!(contracts.documents_elsewhere("Implements hook_form_alter()."));
    assert!(contracts.documents_elsewhere("  implements HOOK_cron()."));
    assert!(!contracts.documents_elsewhere("Builds — the thing."));
    assert!(!contracts.documents_elsewhere("Impl"));
    // The word alone is prose, and the prefix alone names nothing.
    assert!(!contracts.documents_elsewhere("Implementsomething odd."));
    assert!(!contracts.documents_elsewhere("Implements hook_"));
    // A word between the lead and the name. Three docblocks on one real checkout write a
    // project's own hook this way, and coder's own sniff reads them as claims -- it anchors the
    // end of the line and not the word after the lead.
    assert!(contracts.documents_elsewhere("Implements custom hook_report_types_info()."));
    // A name mentioned in passing is still a claim, which is the cost of the line above and is
    // the same answer the sniff gives.
    assert!(contracts.documents_elsewhere("Implements the alter half of hook_form_alter()."));
    // Nothing that names no hook at all: `Implements callback_batch_operation().` and
    // `Implements the magic __toString() method.` are 54 and 22 docblocks of one checkout.
    assert!(!contracts.documents_elsewhere("Implements the magic __toString() method."));
    assert!(
        !contracts.documents_elsewhere("Implements Drupal\\Core\\Ajax\\CommandInterface:render().")
    );
    assert!(!ReturnContracts::default().documents_elsewhere("Implements hook_cron()."));
}

#[test]
fn a_claim_gives_back_where_the_name_it_makes_is_written() {
    // The range is what makes the sentence navigable: nothing else in a comment says where a
    // declaration is named, so a claim that answered only yes or no could be read and not
    // followed.
    let mut contracts = ReturnContracts::default();
    contracts.add_documented_elsewhere("Implements", "hook_", Some("extension"), Some("hook"));
    let rule = &contracts.documentation_conventions()[0];

    let line = " * Implements hook_form_alter().";
    assert_eq!(rule.claim_in(line).map(|at| &line[at]), None);
    let line = "Implements  hook_form_alter().";
    assert_eq!(
        rule.claim_in(line).map(|at| &line[at]),
        Some("hook_form_alter")
    );
}

#[test]
fn every_name_the_convention_marks_is_found_wherever_it_is_written() {
    // `@see hook_theme()` is the other half of the same fact, and a mention in prose is a third.
    // A word that merely contains the prefix is not one of them.
    let mut contracts = ReturnContracts::default();
    contracts.add_documented_elsewhere("Implements", "hook_", Some("extension"), Some("hook"));
    let rule = &contracts.documentation_conventions()[0];

    let text = "Implements hook_form_alter().\n@see hook_theme()\n$hook_info, my_hook_x, hook_";
    assert_eq!(
        rule.references_in(text)
            .into_iter()
            .map(|at| &text[at])
            .collect::<Vec<_>>(),
        ["hook_form_alter", "hook_theme"]
    );
}

#[test]
fn a_default_branch_is_found_by_the_method_name_and_carries_the_position_that_decides() {
    let mut contracts = ReturnContracts::default();
    contracts.add_defaulted("A\\Container", "resolver", 0, "A\\ResolverInterface");
    // Twice, because two providers detecting the same framework must not double the list.
    contracts.add_defaulted("A\\Container", "resolver", 0, "A\\ResolverInterface");

    assert_eq!(
        contracts.defaulted_branches("RESOLVER"),
        [DefaultBranch {
            class: "A\\Container".into(),
            unless_given: 0,
            then: "A\\ResolverInterface".into(),
        }]
    );
    assert!(contracts.defaulted_branches("service").is_empty());
    // Not confused with the chain contract, which settles a union from a different fact.
    assert!(contracts.chained_branches("resolver").is_empty());
}

#[test]
fn an_argument_class_rule_is_found_by_the_method_name_and_carries_the_position_that_names_it() {
    let mut contracts = ReturnContracts::default();
    contracts.add_argument_class("A\\ResolverInterface", "build", 0);
    // Twice, because two providers detecting the same framework must not double the list.
    contracts.add_argument_class("A\\ResolverInterface", "build", 0);

    assert_eq!(
        contracts.argument_class_returns("BUILD"),
        [ArgumentClass {
            class: "A\\ResolverInterface".into(),
            argument: 0,
        }]
    );
    assert!(contracts.argument_class_returns("resolver").is_empty());
    // Not confused with the catalog binding, which reads the same argument and looks it up
    // rather than taking it for the answer.
    assert!(contracts.argument_bindings("build").is_empty());
}

#[test]
fn two_hierarchies_can_contract_the_same_method_name() {
    let mut contracts = ReturnContracts::default();
    contracts.add_unproduced("A\\Query", "execute", BuiltinTy::Null, None, None);
    contracts.add_unproduced("B\\Statement", "execute", BuiltinTy::Null, None, None);
    // Twice, because two providers detecting the same framework must not double the list.
    contracts.add_unproduced("A\\Query", "execute", BuiltinTy::Null, None, None);

    assert_eq!(
        contracts
            .unproduced_declarers("execute", BuiltinTy::Null)
            .count(),
        2
    );
}
