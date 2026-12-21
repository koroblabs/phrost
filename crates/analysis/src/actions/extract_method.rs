//! Moving the selected code into a private method of its own, and calling it where it was.
//!
//! What may move, what it has to be given and what it has to give back is
//! [`method_extraction_at`](phrost_view::IndexView::method_extraction_at), which refuses whatever a
//! call could not stand in for. This lays out the two edits.
//!
//! On a selection only, unlike [`super::extract`]: a cursor is in some expression, and nobody can
//! tell which statements it would mean.
//!
//! # The name is a placeholder that parses
//!
//! The protocol has no way to put the cursor on a name and wait, so the method is called after what
//! it produces where it produces one thing, and `extracted` where it does not. Renaming it after is
//! one keystroke; a menu that asked first is not something a server can show.

use phrost_view::{DocumentedParam, MethodExtraction, MethodParameter, MethodResult};

use super::{
    ActionKind, ActionSubject, CodeAction, DocStyle, Offer, SubjectSites, TextEdit, document,
};

pub(super) struct ExtractMethod;

impl Offer for ExtractMethod {
    fn kind(&self) -> ActionKind {
        ActionKind::Refactor
    }

    fn subject(&self) -> ActionSubject {
        ActionSubject::Expression
    }

    fn run(&self, sites: &SubjectSites<'_, '_>, out: &mut Vec<CodeAction>) {
        let view = sites.view();
        let Some(found) = view.method_extraction_at(sites.at()) else {
            return;
        };
        let Some(code) = view.text_in(found.range) else {
            return;
        };
        let style = DocStyle::named(view.house_style());
        out.push(CodeAction {
            title: format!("Extract method {}()", found.name),
            edits: vec![
                TextEdit::replace(found.range, Self::call(&found)),
                TextEdit::insert(found.at, Self::method(&found, code, style)),
            ],
            preferred: false,
            kind: ActionKind::Refactor,
            fixes: None,
            elsewhere: Vec::new(),
            creates: None,
        });
    }
}

impl ExtractMethod {
    /// What stands where the code did.
    fn call(found: &MethodExtraction) -> String {
        let receiver = match found.is_static {
            true => "self::",
            false => "$this->",
        };
        let arguments: Vec<String> = found
            .parameters
            .iter()
            .map(|parameter| format!("${}", parameter.name))
            .collect();
        let call = format!("{receiver}{}({})", found.name, arguments.join(", "));
        match &found.result {
            MethodResult::Value => call,
            MethodResult::Nothing => format!("{call};"),
            MethodResult::Returned => format!("return {call};"),
            MethodResult::Locals(names) => format!("{} = {call};", Self::handed_back(names)),
        }
    }

    /// `$total`, or `[$total, $count]` for several -- the same text on both sides of the call.
    fn handed_back(names: &[phrost_model::Name]) -> String {
        match names {
            [one] => format!("${one}"),
            several => format!(
                "[{}]",
                several
                    .iter()
                    .map(|name| format!("${name}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    fn method(found: &MethodExtraction, code: &str, style: DocStyle) -> String {
        let (indent, step) = (&found.indent, &found.step);
        let inside = format!("{indent}{step}");
        let mut out = format!("\n\n{indent}{}", Self::docblock(found, style));
        out.push_str(match found.is_static {
            true => "private static function ",
            false => "private function ",
        });
        let parameters: Vec<String> = found.parameters.iter().map(Self::parameter).collect();
        out.push_str(&format!("{}({})", found.name, parameters.join(", ")));
        match (&found.returns.native, &found.result) {
            (Some(native), _) => out.push_str(&format!(": {native}")),
            (None, MethodResult::Nothing) => out.push_str(": void"),
            (None, _) => {}
        }
        // The brace where the project's own style puts one.
        out.push_str(&match style {
            DocStyle::Drupal => " {\n".to_owned(),
            DocStyle::Plain => format!("\n{indent}{{\n"),
        });
        let body = Self::body(found, code, &inside);
        match &found.result {
            MethodResult::Value => out.push_str(&format!("{inside}return {body};\n")),
            MethodResult::Locals(_) if found.ends_assigning.is_some() => {
                out.push_str(&format!("{inside}{body}\n"));
            }
            MethodResult::Locals(names) => out.push_str(&format!(
                "{inside}{body}\n\n{inside}return {};\n",
                Self::handed_back(names)
            )),
            MethodResult::Nothing | MethodResult::Returned => {
                out.push_str(&format!("{inside}{body}\n"));
            }
        }
        out.push_str(&format!("{indent}}}"));
        out
    }

    fn parameter(parameter: &MethodParameter) -> String {
        format!(
            "{}{}{}${}",
            match parameter.is_sensitive {
                true => "#[\\SensitiveParameter] ",
                false => "",
            },
            parameter
                .ty
                .native
                .as_ref()
                .map(|native| format!("{native} "))
                .unwrap_or_default(),
            match parameter.by_reference {
                true => "&",
                false => "",
            },
            parameter.name
        )
    }

    /// The docblock, its last line's indentation included. Empty where the declaration says it all
    /// and the project does not ask for one regardless, as Drupal's standard does.
    fn docblock(found: &MethodExtraction, style: DocStyle) -> String {
        let says_more = found.returns.documented.is_some()
            || found
                .parameters
                .iter()
                .any(|parameter| parameter.ty.documented.is_some());
        let every = style == DocStyle::Drupal;
        if !says_more && !every {
            return String::new();
        }
        let params: Vec<DocumentedParam> = found
            .parameters
            .iter()
            .filter(|parameter| every || parameter.ty.documented.is_some())
            .map(|parameter| DocumentedParam {
                name: parameter.name.clone(),
                ty: parameter
                    .ty
                    .documented
                    .clone()
                    .or_else(|| parameter.ty.native.clone()),
            })
            .collect();
        let returns = found.returns.documented.as_deref().or(found
            .returns
            .native
            .as_deref()
            .or(match found.result {
                MethodResult::Nothing => None,
                _ => Some("mixed"),
            })
            .filter(|_| every));
        document::laid_out(
            &document::Tags {
                params: &params,
                returns,
                throws: &found.throws,
            },
            // `buildTotal` says what the method is about, and `extracted` only where it came from.
            &match found.name.starts_with("extracted") {
                true => super::prose::PLACEHOLDER.to_owned(),
                false => super::prose::summary_of(&found.name),
            },
            &found.indent,
            style,
        )
    }

    /// The body, with what its last statement assigns returned instead where that is all it is for.
    fn body(found: &MethodExtraction, code: &str, inside: &str) -> String {
        let start = usize::from(found.range.start());
        let Some(assigning) = found.ends_assigning else {
            return Self::moved(found, code, start, inside);
        };
        let from = usize::from(assigning.start()) - start;
        let to = usize::from(assigning.end()) - start;
        format!(
            "{}return {}",
            Self::moved(found, &code[..from], start, inside),
            Self::moved(found, &code[to..], start + to, inside)
        )
    }

    /// The code beginning at `start`, at its new depth. A line that begins inside a string is part of a value, and moving
    /// it would change what the program says.
    fn moved(found: &MethodExtraction, code: &str, start: usize, inside: &str) -> String {
        let mut lines = code.split_inclusive('\n');
        let first = lines.next().unwrap_or_default();
        let mut at = start + first.len();
        let rest: Vec<(usize, &str)> = lines
            .map(|line| {
                let here = at;
                at += line.len();
                (here, line)
            })
            .collect();
        let is_data = |at: usize| {
            found
                .strings
                .iter()
                .any(|string| usize::from(string.start()) < at && at < usize::from(string.end()))
        };
        let mut out = first.to_owned();
        for (at, line) in rest {
            if is_data(at) || line.trim().is_empty() {
                out.push_str(line);
                continue;
            }
            out.push_str(inside);
            // A line that starts further out than the code did has less to take off.
            let shared = line
                .bytes()
                .zip(found.depth.bytes())
                .take_while(|(has, takes)| has == takes)
                .count();
            out.push_str(&line[shared..]);
        }
        out
    }
}
