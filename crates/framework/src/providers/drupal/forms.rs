//! A form's element keys, read where the form state is asked for what was submitted.
//!
//! `buildForm(array $form, FormStateInterface $form_state)` writes `$form['email'] = [...]`, and the
//! same class's `submitForm()` and `validateForm()` read `$form_state->getValue('email')` -- by the
//! element's own key, at whatever depth it was written, which is Drupal's default and the only one
//! a string argument can express. 217 such reads in the measured project's own forms, and until this
//! each was a string with nowhere to go from it; 201 of them now go to their element.

use crate::rule::{BuiltKey, InitializingMethod};

/// The form state's accessors whose first argument is an element's key.
///
/// `setErrorByName()` is not one: it takes the element's *name*, which nests with `][` and is a
/// different spelling of the same thing.
pub(super) static BUILT_KEYS: &[BuiltKey] = &[
    reading("getValue"),
    reading("setValue"),
    reading("hasValue"),
    reading("unsetValue"),
    reading("isValueEmpty"),
];

/// A form state accessor reading an element of a render array: an array with a `#` property, whose
/// `#type` says what it is and whose `#parents` can file its value under another key.
const fn reading(method: &'static str) -> BuiltKey {
    BuiltKey {
        class: "Drupal\\Core\\Form\\FormStateInterface",
        method,
        property: "#",
        described_by: "#type",
        filed_under: "#parents",
    }
}

/// `buildForm()` runs before anything else a form does with its own state: the form builder calls
/// it to make the form, on the request that shows it and again on the one that submits it, before
/// `validateForm()` and `submitForm()` -- and a form restored from the cache comes back with what
/// `buildForm()` wrote. So a property it writes is as initialised as one a constructor writes,
/// which is where a form keeps what its route handed it.
///
/// What it gives up is `access()`, which a route's access check runs *before* the form is built: a
/// form reading the property there reads it unset, and this no longer says so. The check never
/// looked at reads, only at whether anything initialises, so that one is outside what it can see.
pub(super) static INITIALIZING_METHODS: &[InitializingMethod] = &[InitializingMethod {
    class: "Drupal\\Core\\Form\\FormInterface",
    method: "buildForm",
}];
