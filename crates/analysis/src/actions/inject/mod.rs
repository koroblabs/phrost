//! Handing a class the service it is written against.
//!
//! `$this->entityTypeManager` in a form nobody has given one, or `\Drupal::service('shop.till')`
//! in a class the container builds: the repair for both is the same four edits in two or three
//! places -- the constructor or a property, the factory or the service definition, the `use` line
//! -- and leaving one out is a class that does not construct. Written together or not at all.
//!
//! Which service a name is about is [`phrost_view::services`], how the class is handed things is
//! [`phrost_view::built_class`]; this writes it the way the class already does: another argument
//! where it passes arguments, another assignment where its factory fills the instance in.
//!
//! Not preferred and not [`super::Offer::unattended`]: a constructor somebody calls by hand, in a
//! test, takes one argument more from now on.

mod definition;
mod listed;

use phrost_model::{TextRange, TextSize, short_name};
use phrost_view::{
    ContainerReach, ImportEdit, ImportKind, IndexView, MemberKind, NameAnchor,
    built_class::{BuiltClass, DeclaredConstructor, HandedBy},
    services::Service,
};

use self::listed::Listed;
use super::{
    ActionKind, ActionSubject, CodeAction, FileEdits, Offer, SubjectSites, TextEdit,
    add_method::AddMissingMethod, doc_tags::tag_edits, new_file::Style, prose,
};
use crate::diagnostics::{member::UNDEFINED_PROPERTY, service_locator::SERVICE_LOCATOR_CALL};

pub(super) struct InjectService;

impl Offer for InjectService {
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::MemberAccess
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        for access in sites.accesses() {
            for service in view.services_missing_at(access) {
                if view.member_existence_checked(access.range.start(), access.name.as_str()) {
                    continue;
                }
                let title = Self::title(&service, access.name.as_str());
                if let Some((edits, elsewhere)) =
                    Self::handed(sites, access.range.start(), access.name.as_str(), &service)
                {
                    out.push(Self::action(title, edits, elsewhere, UNDEFINED_PROPERTY));
                }
            }
        }

        // The reaches are asked for once: finding them reads the whole file, and a selection holds
        // every access in it.
        let calls: Vec<TextRange> = sites
            .accesses()
            .filter(|access| access.kind == MemberKind::Method)
            .map(|access| access.range)
            .collect();
        if calls.is_empty() {
            return;
        }
        for reach in view.container_reaches() {
            if calls.iter().any(|call| reach.range.contains_range(*call)) {
                out.extend(Self::instead_of_fetching(sites, &reach));
            }
        }
    }
}

impl InjectService {
    fn title(service: &Service, property: &str) -> String {
        format!("Inject {} as $this->{property}", service.id)
    }

    fn action(
        title: String,
        edits: Vec<TextEdit>,
        elsewhere: Vec<FileEdits>,
        fixes: &'static str,
    ) -> CodeAction {
        CodeAction {
            title,
            edits,
            preferred: false,
            kind: ActionKind::QuickFix,
            fixes: Some(fixes),
            elsewhere,
            creates: None,
        }
    }

    /// `\Drupal::service('shop.till')` as `$this->till`, with whatever that takes.
    fn instead_of_fetching(
        sites: &SubjectSites<'_, '_>,
        reach: &ContainerReach,
    ) -> Option<CodeAction> {
        let view = sites.view();
        let fetched = view.service_fetched_by(reach)?;
        let class = view.enclosing_class(fetched.range.start())?;
        let property = fetched.property.as_str();
        let read = TextEdit::replace(fetched.range, format!("$this->{property}"));
        if view.holds_service(&class, property, &fetched.service)? {
            return Some(Self::action(
                format!("Use $this->{property}"),
                vec![read],
                Vec::new(),
                SERVICE_LOCATOR_CALL,
            ));
        }
        let (mut edits, elsewhere) =
            Self::handed(sites, fetched.range.start(), property, &fetched.service)?;
        edits.push(read);
        Some(Self::action(
            Self::title(&fetched.service, property),
            edits,
            elsewhere,
            SERVICE_LOCATOR_CALL,
        ))
    }

    /// Every edit that makes `$this->{property}` hold `service` in the class around `at`.
    fn handed(
        sites: &SubjectSites<'_, '_>,
        at: TextSize,
        property: &str,
        service: &Service,
    ) -> Option<(Vec<TextEdit>, Vec<FileEdits>)> {
        let view = sites.view();
        let class = view.built_class_at(at)?;
        let mut writing = Writing {
            view,
            text: view.current_text()?,
            style: Style::named(view.house_style()),
            at,
            indent: AddMissingMethod::indent_at(
                view.current_text()?,
                usize::from(class.first_method),
            ),
            property,
            handed_as: service.handed_as.as_str(),
            imports: Vec::new(),
            edits: Vec::new(),
        };
        let ty = writing.class_name(service.handed_as.as_str());
        let mut elsewhere = Vec::new();
        match &class.handed_by {
            HandedBy::Arguments {
                container,
                fetch,
                call,
                arguments,
            } => {
                writing.constructor_takes(&class, &ty, arguments.len())?;
                let fetched = writing.fetched(container.as_str(), fetch, service, &ty);
                let closes = usize::from(call.end()).checked_sub(1)?;
                let edit = Listed {
                    text: writing.text,
                    items: arguments,
                    closes,
                }
                .with(&fetched)?;
                writing.edits.push(edit);
            }
            HandedBy::Instance {
                container,
                fetch,
                instance,
                returned,
            } => {
                let declared = writing.property_declared(&ty);
                writing.above_first_method(&class, &declared);
                let fetched = writing.fetched(container.as_str(), fetch, service, &ty);
                let indent =
                    AddMissingMethod::indent_at(writing.text, usize::from(returned.start()));
                writing.edits.push(TextEdit::insert(
                    returned.start(),
                    format!("${instance}->{property} = {fetched};\n{indent}"),
                ));
            }
            HandedBy::Inherited { factory, fetch } => {
                let declared = writing.property_declared(&ty);
                let factory = writing.factory_overridden(factory, fetch, service, &ty)?;
                writing.above_first_method(&class, &format!("{declared}\n\n{factory}"));
            }
            HandedBy::Definition { sites: named, rule } => {
                let takes = class
                    .constructor
                    .as_ref()
                    .map_or(0, |constructor| constructor.params.len());
                writing.constructor_takes(&class, &ty, takes)?;
                elsewhere = definition::handing(sites, &class.class, named, rule, takes, service)?;
            }
        }
        Some((writing.finished(), elsewhere))
    }
}

/// The edits to the class's own file, as they are collected.
struct Writing<'a, 'v> {
    view: &'v IndexView<'v>,
    text: &'a str,
    style: Style,
    /// Where the service is wanted, which is the scope a class name is resolved in.
    at: TextSize,
    /// What the class's own methods are indented by.
    indent: String,
    property: &'a str,
    /// The service's type, fully qualified, for a docblock.
    handed_as: &'a str,
    /// Each import with the class it is of.
    imports: Vec<(String, ImportEdit)>,
    edits: Vec<TextEdit>,
}

impl Writing<'_, '_> {
    /// How this file writes a class name, importing it when that is what a short name takes.
    fn class_name(&mut self, fqn: &str) -> String {
        let short = short_name(fqn);
        let means = self
            .view
            .resolve_name(self.at, short, NameAnchor::Relative, ImportKind::ClassLike)
            .is_some_and(|found| found.fqn.as_str().eq_ignore_ascii_case(fqn));
        if means || self.imports.iter().any(|(path, _)| path == fqn) {
            return short.to_owned();
        }
        // Two classes of one short name cannot both have it.
        let taken = self
            .imports
            .iter()
            .any(|(path, _)| short_name(path).eq_ignore_ascii_case(short));
        match self
            .view
            .import_for(self.at, fqn, ImportKind::ClassLike)
            .filter(|_| !taken)
        {
            Some(import) => {
                self.imports.push((fqn.to_owned(), import));
                short.to_owned()
            }
            None => format!("\\{fqn}"),
        }
    }

    /// `$container->get('shop.till')`, or `get(Till::class)` for a service registered as its class.
    fn fetched(&self, container: &str, fetch: &str, service: &Service, ty: &str) -> String {
        let id = match service.id_is_class && *service.id == *service.handed_as.as_str() {
            true => format!("{ty}::class"),
            false => format!("'{}'", service.id),
        };
        format!("${container}->{fetch}({id})")
    }

    /// The property, for a class whose factory fills it in.
    ///
    /// Protected and not readonly: the factory assigns it from the class below as often as not,
    /// and a form is serialized with its services taken out and put back.
    fn property_declared(&self, ty: &str) -> String {
        let summary = prose::param_prose(self.property);
        format!(
            "{}{}protected {ty} ${};",
            self.style.docblock(&self.indent, &summary),
            self.indent,
            self.property
        )
    }

    /// The factory the class inherits, declared over it to fill one property in.
    fn factory_overridden(
        &mut self,
        factory: &phrost_view::OverridableMethod,
        fetch: &str,
        service: &Service,
        ty: &str,
    ) -> Option<String> {
        // By reference or variadic, and the call to the parent is not the names in order.
        if factory.signature.contains(['&', '.']) {
            return None;
        }
        let passed: Vec<&str> = factory
            .signature
            .split('$')
            .skip(1)
            .map(|rest| {
                let end = rest
                    .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .unwrap_or(rest.len());
                &rest[..end]
            })
            .collect();
        let container = *passed.first()?;
        let mut signature = String::new();
        let mut rest = factory.signature.as_str();
        while let Some(at) = rest.find('\\') {
            let end = rest[at..]
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '\\'))
                .map_or(rest.len(), |to| at + to);
            signature.push_str(&rest[..at]);
            let short = self.class_name(&rest[at + 1..end]);
            signature.push_str(&short);
            rest = &rest[end..];
        }
        signature.push_str(rest);

        let fetched = self.fetched(container, fetch, service, ty);
        let passed: Vec<String> = passed.iter().map(|name| format!("${name}")).collect();
        let (indent, inner) = (&self.indent, self.inner());
        Some(format!(
            "{}{indent}{} static function {signature}{}\
             {inner}$instance = parent::{}({});\n\
             {inner}$instance->{} = {fetched};\n\
             {inner}return $instance;\n\
             {indent}}}",
            self.style.docblock(indent, "{@inheritdoc}"),
            factory.visibility.as_str(),
            self.style.opening(indent),
            factory.name,
            passed.join(", "),
            self.property,
        ))
    }

    /// The constructor with one promoted parameter more, or the constructor the class did not have.
    ///
    /// `handed` is how many arguments whoever builds the class passes: a constructor taking any
    /// other number is one this does not understand.
    fn constructor_takes(&mut self, class: &BuiltClass, ty: &str, handed: usize) -> Option<()> {
        let inner = self.inner();
        let Some(constructor) = &class.constructor else {
            if handed != 0 {
                return None;
            }
            let written = format!(
                "{0}public function __construct(\n{inner}protected {ty} ${1},\n{0}) {{\n{0}}}",
                self.indent, self.property
            );
            self.above_first_method(class, &written);
            return Some(());
        };
        if constructor.takes_optional || constructor.params.len() != handed {
            return None;
        }
        let modifiers = constructor.promotes_as.as_deref().unwrap_or("protected");
        let parameter = format!("{modifiers} {ty} ${}", self.property);
        let opens = usize::from(constructor.name_range.end())
            + self
                .text
                .get(usize::from(constructor.name_range.end())..)?
                .find('(')?;
        let after = constructor
            .params
            .last()
            .map_or(opens + 1, |last| usize::from(last.end()));
        let closes = after
            + self
                .text
                .get(after..)?
                .find(|ch: char| !(ch.is_whitespace() || ch == ','))?;
        let listed = Listed {
            text: self.text,
            items: &constructor.params,
            closes,
        };
        let edit = match constructor.params.is_empty() {
            true => listed.with(&format!("\n{inner}{parameter},\n{}", self.indent))?,
            false => listed.with(&parameter)?,
        };
        self.edits.push(edit);
        self.documented(constructor);
        Some(())
    }

    /// The parameter's own `@param`, where the constructor's docblock has one for each of the rest.
    fn documented(&mut self, constructor: &DeclaredConstructor) {
        let declarations = self.view.documented_declarations();
        let Some(docblock) = declarations
            .iter()
            .find(|declaration| declaration.name_range == constructor.name_range)
            .and_then(|declaration| declaration.docblock.as_ref())
        else {
            return;
        };
        let tags = docblock.text.matches("@param").count();
        if tags == 0 || tags < constructor.params.len() {
            return;
        }
        let subject = format!("\\{} ${}", self.handed_as, self.property);
        let prose = prose::param_prose(self.property);
        if let Some(edits) = tag_edits(self.view, docblock, &[("param", vec![(subject, prose)])]) {
            self.edits.extend(edits);
        }
    }

    /// `declaration` as the first thing before the class's methods.
    fn above_first_method(&mut self, class: &BuiltClass, declaration: &str) {
        self.edits.push(TextEdit::insert(
            class.first_method,
            format!("{declaration}\n\n"),
        ));
    }

    /// What a statement of the class's own methods is indented by.
    fn inner(&self) -> String {
        match self.indent.is_empty() {
            true => self.style.step().to_owned(),
            false => self.indent.repeat(2),
        }
    }

    /// The edits, with the imports among them.
    fn finished(mut self) -> Vec<TextEdit> {
        let imports = self.imports.into_iter().map(|(_, import)| import);
        self.edits.extend(
            ImportEdit::joined(imports)
                .into_iter()
                .map(|import| TextEdit::insert(import.at, import.text)),
        );
        self.edits
    }
}
