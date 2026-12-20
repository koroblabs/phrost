//! What the rules a file was ingested under say, as one number a stored index can carry.
//!
//! A stored row is reused for every file whose bytes have not moved, which is sound only if
//! nothing *else* the row was derived from has moved either. The framework rules have: ingest asks
//! them which calls dispatch, which properties state a table, which classes render a template, and
//! a row derived without them holds none of what they would have found. Found on a real Drupal
//! checkout whose stored index held no dispatch at all: every start detected Drupal, confirmed each
//! file's bytes, kept the empty rows, and reported the project's own hooks --
//! `invokeAll('app_core_thing_happened')` in one file, the implementation in another --
//! as implementing nothing. Reproduced by one cold start with core's marker file missing, which is
//! how a checkout looks while composer replaces core, and one start after it with the file back.
//! Nothing would have corrected it short of editing every dispatching file.
//!
//! So the stored index names the rules it was derived under, and an index derived under different
//! ones is refused whole: what a different rule would have found cannot be known without lowering
//! the file again, which is exactly the cost a cold start pays.

use std::{
    fmt::{self, Write},
    hash::Hasher,
};

use super::ReturnContracts;

/// A `fmt::Write` that hashes what it is handed instead of keeping it.
///
/// `Debug` already spells out every rule's whole content, and hashing that spelling as it is
/// produced keeps a few hundred rules from becoming a string nobody reads.
///
/// Except for one thing it spells that is not content: a function pointer, which several rules
/// carry -- how a framework names a migration's table, how it reads a console signature -- and
/// which `Debug` writes as its address. The binary is position-independent and loaded somewhere new
/// on every launch, so an address hashed here would refuse every stored index on every start of a
/// project whose framework installs one, Laravel's among them, while every test passed: both halves
/// of a test run in one process. Which function a rule holds is fixed by the build, and the build
/// stamp beside this already says that, so the digits after a `0x` that starts a token are left out.
pub(crate) struct Fingerprint {
    hasher: rustc_hash::FxHasher,
    /// The previous character seen, to tell a `0x` that starts a token from one inside a word.
    last: char,
    /// A `0` that starts a token, held back until the next character says whether it begins `0x`.
    held_zero: bool,
    /// Inside the hex digits of a `0x`, which are skipped.
    in_hex: bool,
    /// What one `write_str` keeps, reused so the filter does not allocate per call.
    kept: String,
}

impl Fingerprint {
    pub(crate) fn new() -> Self {
        Self {
            hasher: rustc_hash::FxHasher::default(),
            last: ' ',
            held_zero: false,
            in_hex: false,
            kept: String::new(),
        }
    }

    /// Adds one value's whole content, by its `Debug` spelling.
    pub(crate) fn add(&mut self, value: &dyn fmt::Debug) {
        // A separator per value, so two neighbours that trade a character cannot collide -- and so
        // a `0` held back at the end of one value is settled inside it.
        let _ = write!(self, "{value:?}\u{0}");
    }

    pub(crate) fn finish(&self) -> u64 {
        self.hasher.finish()
    }

    fn keep(&mut self, character: char) {
        let starts_token = !(self.last.is_alphanumeric() || self.last == '_');
        if self.in_hex {
            if character.is_ascii_hexdigit() {
                return;
            }
            self.in_hex = false;
        }
        if self.held_zero {
            self.held_zero = false;
            if character == 'x' {
                self.kept.push_str("0x");
                self.in_hex = true;
                self.last = character;
                return;
            }
            self.kept.push('0');
        } else if character == '0' && starts_token {
            self.held_zero = true;
            self.last = character;
            return;
        }
        self.kept.push(character);
        self.last = character;
    }
}

impl Write for Fingerprint {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.kept.clear();
        for character in text.chars() {
            self.keep(character);
        }
        self.hasher.write(self.kept.as_bytes());
        Ok(())
    }
}

impl ReturnContracts {
    /// Adds every rule a framework or the project's configuration installed.
    ///
    /// Destructured whole, so a field added later does not compile until somebody decides which
    /// side it is on. The rules go in, all of them, whether ingest reads them today or not: one that
    /// is hashed and not read costs a cold start when it changes, and one that is read and not hashed
    /// is the bug this exists for. What stays out is what the files themselves fill -- claims, tables,
    /// the catalogs read out of the checkout -- which moves with every file ingested, so hashing it
    /// would refuse every stored index ever written, and none of which an ingest reads.
    pub(crate) fn add_rules_to(&self, out: &mut Fingerprint) {
        let Self {
            unproduced,
            from_argument,
            from_function_argument,
            method_properties,
            accessors,
            fluent_prefixes,
            unlisted,
            rendered,
            render_arrays,
            shared_template_data,
            component_calls,
            rendering_classes,
            configured_this,
            declared_inputs,
            written_schema,
            named_after,
            named_arguments,
            keyed_returns,
            filled_returns,
            macro_registrars,
            stated,
            prefixed_methods,
            invokes_callback,
            chained,
            chained_operands,
            defaulted,
            argument_class,
            documented_elsewhere,
            user_facing_docblocks,
            container,
            dispatchers,
            through_argument,
            keyed_by_call,
            magic_properties,
            mixin_methods,
            tabled,
            declared_tables,
            attribute_keys,
            derived_keys,
            derived_names,
            array_keys,
            documented_keys,
            attributes_in,
            annotation_values,
            config_references,
            twig_loaders,
            twig_contexts,
            twig_inlines,
            constructed_entries,
            construction_methods,
            twig_callables,
            class_keyed_files,
            closed,
            // What a call in some file dispatched: filled by ingest itself.
            dispatched: _,
            // The catalogs, and the keys in them that are the project's own: read out of the
            // checkout's configuration, which a reconfiguration reads again, and asked by requests
            // rather than by ingest.
            catalogs: _,
            own_keys: _,
            // Keys a declaration claimed: filled by ingest.
            declared: _,
            // What a class's own declaration implies, claimed as each file is installed.
            implied_mixins: _,
            opened_methods: _,
            tag_sources: _,
            // The tables a checkout's files state, and the kind of each key that finds one.
            tables: _,
            kinds: _,
        } = self;
        let rules: [&dyn fmt::Debug; 53] = [
            unproduced,
            from_argument,
            from_function_argument,
            method_properties,
            accessors,
            fluent_prefixes,
            unlisted,
            rendered,
            render_arrays,
            shared_template_data,
            component_calls,
            rendering_classes,
            configured_this,
            declared_inputs,
            written_schema,
            named_after,
            named_arguments,
            keyed_returns,
            filled_returns,
            macro_registrars,
            stated,
            prefixed_methods,
            invokes_callback,
            chained,
            chained_operands,
            defaulted,
            argument_class,
            documented_elsewhere,
            user_facing_docblocks,
            container,
            dispatchers,
            through_argument,
            keyed_by_call,
            magic_properties,
            mixin_methods,
            tabled,
            declared_tables,
            attribute_keys,
            derived_keys,
            derived_names,
            array_keys,
            documented_keys,
            attributes_in,
            annotation_values,
            config_references,
            twig_loaders,
            twig_contexts,
            twig_inlines,
            constructed_entries,
            construction_methods,
            twig_callables,
            class_keyed_files,
            closed,
        ];
        for rule in rules {
            out.add(rule);
        }
    }
}
