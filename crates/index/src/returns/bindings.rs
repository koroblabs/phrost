//! What a call's arguments and a template's variables are bound to: arguments naming a catalog key,
//! rendered templates and their data, invoked callbacks, and bindings forwarded through a wrapper.

use super::*;

impl ReturnContracts {
    /// Records that `class::method` returns whatever the argument at `at` names in `catalog`.
    ///
    /// `suffix` is what the method appends before looking the key up, empty for the usual case; it is
    /// a parameter of the one constructor rather than a second constructor beside it, because a
    /// second constructor is how one of the two comes to be missing a rule the other has.
    pub fn bind_argument(
        &mut self,
        class: &str,
        method: &str,
        at: u16,
        suffix: &str,
        catalog: &str,
    ) {
        self.bind(
            method,
            ArgumentBinding {
                class: class.into(),
                at,
                suffix: suffix.into(),
                catalog: catalog.into(),
                asks: false,
            },
        );
    }

    /// Records that `class::method` asks whether its first argument is a key of `catalog`.
    pub fn bind_key_test(&mut self, class: &str, method: &str, catalog: &str) {
        self.bind(
            method,
            ArgumentBinding {
                class: class.into(),
                at: 0,
                suffix: "".into(),
                catalog: catalog.into(),
                asks: true,
            },
        );
    }

    fn bind(&mut self, method: &str, binding: ArgumentBinding) {
        let bindings = entry(&mut self.from_argument, method);
        if !bindings.contains(&binding) {
            bindings.push(binding);
        }
    }

    /// The bindings for `method`, empty when it has none.
    pub fn argument_bindings(&self, method: &str) -> &[ArgumentBinding] {
        find(&self.from_argument, method).map_or(&[], Vec::as_slice)
    }

    /// Records that the free function `function` returns whatever its argument at `at` names in
    /// `catalog`.
    pub fn bind_function_argument(&mut self, function: &str, at: u16, catalog: &str) {
        let binding = FunctionArgument {
            at,
            catalog: catalog.into(),
        };
        match self
            .from_function_argument
            .iter_mut()
            .find(|(name, _)| name.eq_ignore_ascii_case(function))
        {
            Some((_, existing)) => *existing = binding,
            None => self.from_function_argument.push((function.into(), binding)),
        }
    }

    /// The binding for the free function `function`, fully qualified.
    /// Records that `function` renders the template its argument `name_at` names, handing it the
    /// variables of the array at `data_at` -- and, where it `inherits`, every variable where the
    /// call is besides.
    pub fn bind_rendered_template(
        &mut self,
        function: &str,
        name_at: u16,
        data_at: u16,
        inherits: bool,
    ) {
        let function = function.trim_start_matches('\\');
        self.rendered
            .retain(|(known, ..)| !known.eq_ignore_ascii_case(function));
        self.rendered
            .push((function.into(), name_at, data_at, inherits));
    }

    /// Records that `class::method($name, $value)` hands every template the variable `$name` -- and
    /// so does `helper()->method(...)`, when a function called with nothing hands back the instance.
    pub fn bind_shared_template_data(&mut self, class: &str, method: &str, helper: Option<&str>) {
        let rule = SharedTemplateRule {
            class: class.trim_start_matches('\\').into(),
            method: method.into(),
            helper: helper.map(Box::from),
        };
        if !self.shared_template_data.contains(&rule) {
            self.shared_template_data.push(rule);
        }
    }

    /// Records that `function(name, key: value, ...)` renders the template `prefix` + `name` with
    /// those variables -- a component tag as a template reader writes it.
    pub fn bind_component_call(&mut self, function: &str, prefix: &str) {
        let rule = (function.into(), prefix.into());
        if !self.component_calls.contains(&rule) {
            self.component_calls.push(rule);
        }
    }

    /// Records that a class descending from `class` is the `$this` of the template it renders, and
    /// that one declared under `namespace` with no say renders the one its name spells below
    /// `templates`.
    pub fn bind_rendering_class(&mut self, class: &str, namespace: &str, templates: &str) {
        let rule = (
            class.trim_start_matches('\\').into(),
            namespace.trim_matches('\\').into(),
            templates.into(),
        );
        if !self.rendering_classes.contains(&rule) {
            self.rendering_classes.push(rule);
        }
    }

    /// Records a call naming the class a callee's bound closures run as.
    pub fn bind_configured_this(&mut self, rule: crate::ConfiguredThisRule) {
        if !self.configured_this.contains(&rule) {
            self.configured_this.push(rule);
        }
    }

    /// The calls naming the class a callee's bound closures run as.
    pub fn configured_this(&self) -> &[crate::ConfiguredThisRule] {
        &self.configured_this
    }

    /// Records a class declaring, in a property's string, the inputs a method reads by name.
    pub fn bind_declared_inputs(&mut self, rule: crate::DeclaredInputsRule) {
        self.declared_inputs.push(rule);
    }

    /// The classes declaring inputs in a property's string.
    pub fn declared_inputs(&self) -> &[crate::DeclaredInputsRule] {
        &self.declared_inputs
    }

    /// Records a static method handing back the class named after the one it was called on.
    pub fn bind_named_after(&mut self, rule: NamedAfterRule) {
        self.named_after.push(rule);
    }

    /// The static methods handing back a class named after their caller.
    pub fn named_after(&self) -> &[NamedAfterRule] {
        &self.named_after
    }

    /// Records a template a subclass fills by its own name where it writes nothing.
    pub fn bind_named_argument(&mut self, rule: NamedArgumentRule) {
        self.named_arguments.push(rule);
    }

    /// The templates subclasses fill by their own names.
    pub fn named_arguments(&self) -> &[NamedArgumentRule] {
        &self.named_arguments
    }

    /// Records how a framework's migrations write a table, and which classes are its rows.
    pub fn bind_written_schema(&mut self, rule: crate::schema::WrittenSchemaRule) {
        self.written_schema.push(rule);
    }

    /// How the project's migrations write its tables -- see [`crate::schema`].
    pub fn written_schema(&self) -> &[crate::schema::WrittenSchemaRule] {
        &self.written_schema
    }

    /// The classes whose instance renders their own template, as `(class, namespace, templates)`.
    pub fn rendering_classes(&self) -> &[(Box<str>, Box<str>, Box<str>)] {
        &self.rendering_classes
    }

    /// The calls a component tag is written as, as `(function, prefix)`.
    pub fn component_calls(&self) -> &[(Box<str>, Box<str>)] {
        &self.component_calls
    }

    /// The calls handing every template a variable.
    pub fn shared_template_data(&self) -> &[SharedTemplateRule] {
        &self.shared_template_data
    }

    /// Records an array that renders the template it names.
    pub fn bind_render_array(&mut self, rule: crate::renders::RenderArrayRule) {
        if !self.render_arrays.contains(&rule) {
            self.render_arrays.push(rule);
        }
    }

    /// Every array that renders the template it names, as the frameworks stated them.
    pub fn render_arrays(&self) -> &[crate::renders::RenderArrayRule] {
        &self.render_arrays
    }

    /// The functions that render a template, as `(function, name_at, data_at, inherits)`.
    pub fn rendered_templates(&self) -> &[(Box<str>, u16, u16, bool)] {
        &self.rendered
    }

    /// Records that a literal key `catalog` does not list holds `holds`, unless it contains
    /// `outside`.
    pub fn bind_unlisted_key(
        &mut self,
        catalog: &str,
        holds: phrost_model::BuiltinTy,
        outside: &str,
    ) {
        self.unlisted.retain(|(known, _, _)| **known != *catalog);
        self.unlisted.push((catalog.into(), holds, outside.into()));
    }

    /// What `key` holds in `catalog` where the catalog does not list it, when the catalog says.
    pub fn unlisted_shape(&self, catalog: &str, key: &str) -> Option<phrost_model::BuiltinTy> {
        self.unlisted
            .iter()
            .find(|(known, _, _)| **known == *catalog)
            .filter(|(_, _, outside)| outside.is_empty() || !key.contains(&**outside))
            .map(|&(_, holds, _)| holds)
    }

    pub fn function_argument_binding(&self, function: &str) -> Option<&FunctionArgument> {
        let function = function.strip_prefix('\\').unwrap_or(function);
        self.from_function_argument
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(function))
            .map(|(_, binding)| binding)
    }

    /// Records that `class::method` calls the callback at `argument` with `parameters`.
    ///
    /// One row per argument position, because a method taking its callback in two places is two
    /// claims -- see the framework seam's `InvokedCallback::argument`.
    pub fn add_invoked_callback(
        &mut self,
        class: &str,
        method: &str,
        argument: usize,
        parameters: &[Option<&'static str>],
    ) {
        let rows = entry(&mut self.invokes_callback, method);
        let row = InvokedCallbackRow {
            class: class.into(),
            argument,
            parameters: parameters
                .iter()
                .map(|named| named.map(Box::<str>::from))
                .collect(),
        };
        if !rows.contains(&row) {
            rows.push(row);
        }
    }

    /// What `method` hands the callbacks it is given, empty when it hands none.
    pub fn invoked_callbacks(&self, method: &str) -> &[InvokedCallbackRow] {
        find(&self.invokes_callback, method).map_or(&[], Vec::as_slice)
    }

    /// Records that `class::method` returns whatever `through`'s first argument named in `catalog`.
    pub fn forward_argument(
        &mut self,
        class: &str,
        method: &str,
        through: &str,
        catalog: &str,
        yields: Forwarded,
    ) {
        let bindings = entry(&mut self.through_argument, method);
        let binding = ForwardedBinding {
            class: class.into(),
            through: through.into(),
            catalog: catalog.into(),
            yields,
        };
        if !bindings.contains(&binding) {
            bindings.push(binding);
        }

        // The same rule, indexed by the call that writes the key. Built here rather than derived on
        // demand so that one rule cannot reach one index and not the other.
        let keys = entry(&mut self.keyed_by_call, through);
        let key = ForwardedKey {
            returns: class.into(),
            catalog: catalog.into(),
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }

    /// The forwarded bindings for `method`, empty when it has none.
    pub fn forwarded_bindings(&self, method: &str) -> &[ForwardedBinding] {
        find(&self.through_argument, method).map_or(&[], Vec::as_slice)
    }

    /// The catalogs a literal first argument to `method` is a key of, empty when it writes none.
    ///
    /// Several rules can name one call -- five methods forward what `getStorage` was asked for --
    /// and they collapse to the catalogs and the classes involved, because that is all a reader of
    /// the key needs. A duplicate here would be a second report on one literal.
    pub fn forwarded_keys(&self, method: &str) -> &[ForwardedKey] {
        find(&self.keyed_by_call, method).map_or(&[], Vec::as_slice)
    }
}
