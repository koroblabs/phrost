//! The file an action creates, and how a PHP one is laid out.

use std::path::PathBuf;

/// A file an action writes. It does not exist: the client is told to refuse if it does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NewFile {
    pub path: PathBuf,
    pub text: String,
}

/// The layout a new file takes, from the project's house style.
#[derive(Clone, Copy)]
pub(super) struct Style {
    drupal: bool,
}

impl Style {
    pub(super) fn named(house: Option<&str>) -> Self {
        Self {
            drupal: house == Some("drupal"),
        }
    }

    /// One level of indentation.
    pub(super) fn step(self) -> &'static str {
        match self.drupal {
            true => "  ",
            false => "    ",
        }
    }

    /// The docblock Drupal's standard asks for above every class and method, and nothing elsewhere:
    /// it would only repeat the name.
    pub(super) fn docblock(self, indent: &str, summary: &str) -> String {
        match self.drupal {
            true => format!("{indent}/**\n{indent} * {summary}\n{indent} */\n"),
            false => String::new(),
        }
    }

    /// An empty method body with one statement, at one level in.
    pub(super) fn method(self, summary: &str, header: &str, statement: &str) -> String {
        let step = self.step();
        let docblock = self.docblock(step, summary);
        let opens = self.opening(step);
        format!("{docblock}{step}{header}{opens}{step}{step}{statement}\n{step}}}")
    }

    /// A method's opening brace and the line break after it, for one indented by `indent`.
    pub(super) fn opening(self, indent: &str) -> String {
        match self.drupal {
            true => " {\n".to_owned(),
            false => format!("\n{indent}{{\n"),
        }
    }
}

impl Style {
    /// A constructor that takes `parameters` as private readonly properties, one to a line.
    pub(super) fn promoting_constructor(self, class: &str, parameters: &[String]) -> String {
        let step = self.step();
        let docblock = self.docblock(step, &format!("Constructs a new {class} object."));
        let promoted: String = parameters
            .iter()
            .map(|parameter| format!("{step}{step}private readonly {parameter},\n"))
            .collect();
        let body = match self.drupal {
            true => " {}".to_owned(),
            false => format!(" {{\n{step}}}"),
        };
        format!("{docblock}{step}public function __construct(\n{promoted}{step}){body}")
    }
}

/// One class-like in a file of its own.
pub(super) struct PhpFile<'a> {
    pub(super) strict_types: bool,
    pub(super) namespace: Option<&'a str>,
    pub(super) imports: &'a [String],
    /// What it is, for the docblock of a style that has one.
    pub(super) summary: String,
    /// `interface Foo`, `final class FooTest extends TestCase`.
    pub(super) header: String,
    /// Each member with its own indentation and no newline after it.
    pub(super) members: &'a [String],
}

impl PhpFile<'_> {
    pub(super) fn written(&self, style: Style) -> String {
        let mut sections = vec!["<?php".to_owned()];
        if self.strict_types {
            sections.push("declare(strict_types=1);".to_owned());
        }
        if let Some(namespace) = self.namespace {
            sections.push(format!("namespace {namespace};"));
        }
        if !self.imports.is_empty() {
            sections.push(self.imports.join("\n"));
        }
        let members = self.members.join("\n\n");
        let body = match (style.drupal, members.is_empty()) {
            (false, true) => "\n{\n}".to_owned(),
            (false, false) => format!("\n{{\n{members}\n}}"),
            (true, true) => " {\n\n}".to_owned(),
            (true, false) => format!(" {{\n\n{members}\n\n}}"),
        };
        sections.push(format!(
            "{}{}{body}",
            style.docblock("", &self.summary),
            self.header
        ));
        format!("{}\n", sections.join("\n\n"))
    }
}
