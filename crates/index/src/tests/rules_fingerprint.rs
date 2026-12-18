//! Which differences between two sets of rules the stored index's fingerprint sees.
//!
//! The fingerprint is compared across processes, and a test compares it inside one -- so a part of
//! a rule that moves between processes reads as stable here. A function pointer is that part:
//! `Debug` writes it as an address, and a position-independent binary is loaded somewhere new on
//! every launch. Two *different* functions stand in for one function at two addresses.

use crate::{NamedAfterRule, ProjectSkeleton};

fn named_after(method: &str, name: fn(&str, &str) -> String) -> u64 {
    let mut skeleton = ProjectSkeleton::new();
    skeleton.returns_mut().bind_named_after(NamedAfterRule {
        class: "Factory".into(),
        method: method.into(),
        unless: Vec::new(),
        app_directory: "app".into(),
        default_namespace: "App".into(),
        name,
    });
    skeleton.rules_fingerprint()
}

fn first(caller: &str, _: &str) -> String {
    caller.to_owned()
}

fn second(_: &str, called: &str) -> String {
    called.to_owned()
}

#[test]
fn where_a_rule_s_function_was_loaded_is_not_part_of_it() {
    assert_ne!(
        format!("{:?}", first as fn(&str, &str) -> String),
        format!("{:?}", second as fn(&str, &str) -> String),
        "the two stand-ins must print differently, or this proves nothing"
    );
    assert_eq!(named_after("for", first), named_after("for", second));
}

#[test]
fn what_a_rule_says_is() {
    assert_ne!(named_after("for", first), named_after("new", first));
    assert_ne!(
        ProjectSkeleton::new().rules_fingerprint(),
        named_after("for", first)
    );
}
