//! Reading a function body: local scopes, and what a local's declaration says it is.
//!
//! Only for open buffers, because only they have bodies. Nothing here resolves a name to a class or
//! reaches another file: it answers questions that a single file's own text settles, and hands back
//! a written type reference for a layer with a catalog to resolve.
//!
//! # Why scopes are a chain and not a lookup
//!
//! PHP's local scope is a function, not a block — `if ($x) { $y = 1; }` leaves `$y` defined after
//! the block. So the only nesting that matters is function nesting, and closures are where it
//! happens. Their capture rules differ in a way that changes the answer:
//!
//! - A **closure** sees only its own parameters and what its `use (...)` clause names. A variable it
//!   neither declares nor captures is undefined inside it, and answering from the method around it
//!   would describe something that is not there.
//! - An **arrow function** captures by value automatically, so an outer variable really is the outer
//!   one and the search continues outward.
//!
//! Getting this backwards produces the worst kind of wrong answer: a name that exists outside with a
//! different type, described confidently.

mod aliases;
mod arrow_convertible;
mod assignment_sites;
mod binding;
mod bound_closures;
mod calls;
mod caught;
mod certainly_bound;
mod children;
mod clone_with;
mod constant_value;
mod detachable;
mod discarded_calls;
mod documented;
mod early_reads;
mod elements;
mod existence;
mod extractable;
mod facts;
mod filled_slots;
mod flow;
mod inlinable;
mod invertible;
mod iteration;
mod kept_by_callback;
mod keyed_elements;
mod liveness;
mod locals;
mod matches;
mod members;
mod narrowing;
mod object_context;
mod occurrences;
mod parameter_uses;
mod path;
mod proved_memo;
mod range_nest;
mod reach;
mod reference_loops;
mod relative;
mod returns;
mod scope;
mod skipped_paths;
mod slot_value;
mod string_contexts;
mod subscripts;
mod switch_convertible;
mod throws;
mod variables;
mod walk;
mod wrappable;
mod written_properties;

#[cfg(test)]
mod tests;

pub use self::{
    arrow_convertible::{ArrowConvertible, arrow_convertible_at},
    assignment_sites::{
        AssignmentSite, AssignmentTarget, assignment_sites, cloned_property_writes,
        computed_this_writes, this_properties_tested_for_absence,
    },
    bound_closures::{ClosureThis, bound_closure_scope, bound_scope_names, closure_this_at},
    calls::{
        ArgumentSite, CallSite, CallTarget, a_call_is_named_at, call_site_at, call_sites,
        call_sites_in, enclosing_call, offset_write_calls,
    },
    constant_value::{NamedConstant, constants_only},
    detachable::{Detachable, DetachedInput, DetachedReturns, detachable_at},
    discarded_calls::discarded_calls,
    early_reads::{EarlyRead, locals_read_before_bound},
    elements::{ElementWrite, element_written},
    existence::{ExistenceTests, existence_tests},
    extractable::{Extractable, extractable_at, literal_at},
    filled_slots::{
        FilledSlot, SlotFill, slot_written_in_scope, slots_filled_in_scope, slots_filled_since,
    },
    flow::{falls_off_end, unreachable_regions},
    inlinable::{
        InlinableBody, InlinedReturns, ParameterUse, Reached, ValueTaken, WholeStatement,
        call_named_at, calls_a_computed_name, inlinable_body, is_walked_by_reference, reached,
        reads_only_locals, statement_of_call, variables_written_in,
    },
    invertible::{InsteadOfElse, InvertibleIf, invertible_at},
    iteration::{IteratedSubject, iterated_subjects},
    kept_by_callback::kept_by_callback,
    keyed_elements::{KeyedElement, keyed_element_at, keyed_elements, keyed_siblings_at},
    liveness::PassedAway,
    locals::{
        BindingKind, LocalBinding, bound_on_some_path, element_key_name, local_binding, local_name,
        locals_in_scope,
    },
    matches::{MatchSite, MatchSiteArm, match_sites},
    members::{
        ExistenceCheck, existence_checked, member_site_at, member_sites, null_suppressed_ranges,
        string_literal_at,
    },
    narrowing::{
        Callee, ClassTestCall, PassedAs, PassedPaths, PassedTo, callee_of, class_test_call,
        narrowed_at, narrowed_this, passed_by_reference, passed_by_statement, passed_to_any_call,
        passed_to_calls, type_predicate,
    },
    object_context::{OutOfContext, Written, out_of_context},
    occurrences::visit_every_expression,
    occurrences::{
        NeverBound, NeverRead, Occurrence, OccurrenceKind, local_occurrences, locals_never_bound,
        locals_never_read,
    },
    parameter_uses::{ArgumentEffect, argument_effect, parameter_uses, variable_uses},
    path::{
        ArgumentsKey, CallSource, ElementKey, MemberSite, OperandSite, Otherwise, PathRoot,
        PathStep, Refused, SiteKind, Unless, ValuePath, WriteSite, local_path, value_path_of,
    },
    proved_memo::{Asserts, NoAssertions, ProvedMemo},
    relative::relative_class_at,
    returns::{return_sites, returned_values},
    slot_value::{SlotValue, assigned_properties, slot_value},
    string_contexts::converted_to_string,
    subscripts::{SubscriptSite, TestedKey, keyed_subscript_sites, subscript_sites, tested_keys},
    switch_convertible::{SwitchArm, SwitchAssigns, SwitchConvertible, switch_convertible_at},
    throws::{CatchScope, ThrowSite, catch_scopes, throw_sites},
    variables::{
        Assigned, VariableSite, assignments, local_declaration, promoting_parameter, variable_at,
    },
    walk::{AssertsArguments, NeverReturns, visit_every_statement},
    wrappable::{Wrappable, wrappable_at},
    written_properties::properties_written_in,
};

/// Whether `at` is in the condition of an `if`, an `elseif` or a ternary rather than in any arm --
/// where a write can be the very thing the condition tests.
pub fn written_in_a_condition(hir: &phrost_hir::FileHir, at: phrost_model::TextSize) -> bool {
    facts::BodyFacts::of(hir).condition_of(at).is_some()
}
