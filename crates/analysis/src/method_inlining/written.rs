//! One call replaced by what it ran: names, brackets and indentation as the place has them.

use phrost_model::{Name, RelativeTy, TextRange, TextSize, Visibility};
use phrost_view::{
    ImportEdit, ImportKind, IndexView, NameAnchor,
    inlined::{CallPlace, CalledOn, HoleOf, Shape},
};

use super::{
    fills::{Fill, Given, keeps_the_order},
    plan::InlinePlan,
};
use crate::{TextEdit, actions::names::ClassNames, references::family::ancestors_of};

pub(super) type Refused = String;

/// What stands where a call did.
pub(super) struct Done {
    pub(super) range: TextRange,
    pub(super) text: String,
    pub(super) shape: Shape,
}

pub(super) struct Writer<'a, 'v> {
    pub(super) plan: &'a InlinePlan,
    pub(super) view: &'a IndexView<'v>,
    names: ClassNames<'a, 'v>,
    done: Vec<Done>,
    pub(super) after_reads: usize,
}

/// What a hole of the body is filled with.
pub(super) struct Filled {
    pub(super) text: String,
    pub(super) shape: Shape,
}

/// Every hole's value, by what the hole is of.
pub(super) struct Filling {
    pub(super) this: Filled,
    pub(super) parameters: Vec<Filled>,
    pub(super) locals: Vec<(Name, String)>,
}

impl<'a, 'v> Writer<'a, 'v> {
    pub(super) fn new(
        plan: &'a InlinePlan,
        view: &'a IndexView<'v>,
        first: Option<TextSize>,
    ) -> Self {
        Self {
            plan,
            view,
            names: ClassNames::at(view, first.unwrap_or_default()),
            done: Vec::new(),
            after_reads: 0,
        }
    }

    pub(super) fn into_edits(self) -> (Vec<TextEdit>, impl Iterator<Item = ImportEdit>) {
        let edits =
            self.done
                .iter()
                .filter(|one| {
                    !self.done.iter().any(|other| {
                        other.range != one.range && other.range.contains_range(one.range)
                    })
                })
                .map(|one| TextEdit::replace(one.range, one.text.clone()))
                .collect();
        (edits, self.names.into_imports())
    }

    /// Replaces one call. The error is a sentence about it.
    pub(super) fn place(&mut self, place: &CallPlace) -> Result<(), Refused> {
        self.belongs(place)?;
        let fills = self.fills(place)?;
        let as_value = self.as_value(place, &fills);
        let done = match (as_value, &place.statement) {
            (Ok(done), _) => done,
            (Err(why), None) => return Err(why),
            (Err(_), Some(_)) => self.as_statements(place, &fills)?,
        };
        self.done.push(done);
        Ok(())
    }

    pub(super) fn is_at_home(&self, place: &CallPlace) -> bool {
        place.class == self.plan.container
    }

    /// Whether the code means there what it means where it is.
    fn belongs(&self, place: &CallPlace) -> Result<(), Refused> {
        let method = &self.plan.method;
        if let CalledOn::Object { nullsafe: true, .. } = place.on {
            return Err("`?->` runs nothing at all on null, and its code would.".into());
        }
        if self.view.current_file_id() != Some(self.plan.file)
            && let Some(word) = &method.of_its_file
        {
            return Err(format!("`{word}` in its body is about the file it is in."));
        }
        let through_the_class = matches!(place.on, CalledOn::Nobody) && !method.this.is_empty();
        if through_the_class && self.plan.container.is_some() {
            return Err("Its body uses `$this`, and this call is on no object.".into());
        }
        if self.is_at_home(place) {
            return Ok(());
        }
        if self.plan.is_in_a_trait {
            return Err("It is a trait's, and is a part of each class that uses it.".into());
        }
        if let Some(word) = &method.of_its_class {
            return Err(format!("`{word}` in its body is about the class it is in."));
        }
        let Some(hidden) = &method.hidden else {
            return Ok(());
        };
        let is_below = || {
            let above = |class: &Name| ancestors_of(self.view, class.as_str());
            place
                .class
                .as_ref()
                .zip(self.plan.container.as_ref())
                .is_some_and(|(class, container)| above(class).contains(container))
        };
        if hidden.visibility == Visibility::Protected && is_below() {
            return Ok(());
        }
        let how = match hidden.visibility {
            Visibility::Private => "private",
            _ => "protected",
        };
        let name = &hidden.name;
        Err(match hidden.only_written {
            true => format!("Its body writes `{name}`, which nothing here may write."),
            false => {
                format!("Its body uses `{name}`, which is {how} and cannot be reached from here.")
            }
        })
    }

    /// The source at `range`, with whatever was replaced inside it.
    pub(super) fn text_at(&self, range: TextRange) -> String {
        let mut inside: Vec<&Done> = self
            .done
            .iter()
            .filter(|one| range.contains_range(one.range))
            .collect();
        inside.sort_by_key(|one| (one.range.start(), std::cmp::Reverse(one.range.end())));
        let mut out = String::new();
        let mut at = range.start();
        for one in inside {
            if one.range.start() < at {
                continue;
            }
            out.push_str(
                self.view
                    .text_in(TextRange::new(at, one.range.start()))
                    .unwrap_or_default(),
            );
            out.push_str(&one.text);
            at = one.range.end();
        }
        out.push_str(
            self.view
                .text_in(TextRange::new(at, range.end()))
                .unwrap_or_default(),
        );
        out
    }

    pub(super) fn value_of(&self, given: &Given<'_>) -> Filled {
        match given {
            Given::Passed(value) => Filled {
                text: self.text_at(value.range),
                shape: self
                    .done
                    .iter()
                    .find(|one| one.range == value.range)
                    .map_or(value.shape, |one| one.shape),
            },
            Given::Text("$this") => Filled {
                text: "$this".to_owned(),
                shape: Shape::This,
            },
            Given::Text(written) => Filled {
                text: (*written).to_owned(),
                // An expression of constants is an operator's, and a bracket too many is harmless.
                shape: match written.contains(' ') && !written.starts_with(['\'', '"', '[']) {
                    true => Shape::Loose,
                    false => Shape::Atom,
                },
            },
        }
    }

    /// The call as the value its method returns, where every argument can stand where its
    /// parameter is read.
    fn as_value(&mut self, place: &CallPlace, fills: &[Fill<'_>]) -> Result<Done, Refused> {
        let method = &self.plan.method;
        let Some(value) = &method.value else {
            return Err(
                "It is more than one `return`, and this call is a part of something larger.".into(),
            );
        };
        if place.is_borrowed && value.is_a_place {
            return Err("What this call gives back is taken by reference.".into());
        }
        let mut after_reads = 0;
        for fill in fills {
            self.stands_directly(fill, false)?;
            after_reads += usize::from(fill.runs_after_a_read());
        }
        keeps_the_order(fills)?;
        let filling = self.filling(fills);
        let (instead, indent) = match self.kept_break(place, &filling, value.range) {
            Some((written, indent)) => (vec![written], indent),
            None => (Vec::new(), self.view.indentation_at(place.range.start())),
        };
        let text = self.written(value.range, place, &filling, &instead, &indent)?;
        // `return $value;` is whatever was passed for it.
        let shape = match method
            .code
            .holes
            .iter()
            .find(|hole| hole.range == value.range)
        {
            Some(hole) => match hole.of {
                HoleOf::Parameter(index) => filling.parameters[index].shape,
                HoleOf::This => filling.this.shape,
                _ => value.shape,
            },
            None => value.shape,
        };
        let written = place
            .slot
            .written(shape, &text)
            .ok_or("Only a variable can stand where this call does.")?;
        self.after_reads += after_reads;
        let shape = match written == text {
            true => shape,
            false => Shape::Atom,
        };
        Ok(Done {
            range: place.range,
            text: written,
            shape,
        })
    }

    /// The receiver with the line break a chain has after it, where the value is a chain as well,
    /// and what the lines of that chain are indented by.
    fn kept_break(
        &self,
        place: &CallPlace,
        filling: &Filling,
        value: TextRange,
    ) -> Option<((TextRange, String), String)> {
        let CalledOn::Object {
            breaks: Some(blank),
            ..
        } = &place.on
        else {
            return None;
        };
        let code = &self.plan.method.code;
        let first = code
            .holes
            .iter()
            .find(|hole| hole.range.start() == value.start() && hole.of == HoleOf::This)?;
        let after = TextRange::new(first.range.end(), value.end());
        if !code.slice(after).starts_with("->") {
            return None;
        }
        let receiver = first.slot.written(filling.this.shape, &filling.this.text)?;
        let indent = blank.rsplit('\n').next().unwrap_or_default().to_owned();
        Some(((first.range, format!("{receiver}{blank}")), indent))
    }

    /// Every value going straight where it is read, and the locals by their own names.
    fn filling(&self, fills: &[Fill<'_>]) -> Filling {
        let mut filled = fills.iter().map(|fill| self.value_of(&fill.given));
        let this = filled.next().unwrap_or(Filled {
            text: "$this".to_owned(),
            shape: Shape::This,
        });
        Filling {
            this,
            parameters: filled.collect(),
            locals: Vec::new(),
        }
    }

    /// The body's code at `range`, every hole filled, with `instead` written over parts of it.
    pub(super) fn written(
        &mut self,
        range: TextRange,
        place: &CallPlace,
        filling: &Filling,
        instead: &[(TextRange, String)],
        indent: &str,
    ) -> Result<String, Refused> {
        let plan = self.plan;
        let code = &plan.method.code;
        let mut edits: Vec<(TextRange, String)> = instead.to_vec();
        for hole in &code.holes {
            if !range.contains_range(hole.range)
                || instead
                    .iter()
                    .any(|(over, _)| over.contains_range(hole.range))
            {
                continue;
            }
            let fits = |filled: &Filled| {
                hole.slot
                    .written(filled.shape, &filled.text)
                    .ok_or("Its body reads a variable where nothing but a variable can stand.")
            };
            let text = match &hole.of {
                HoleOf::This => fits(&filling.this)?,
                HoleOf::Parameter(index) => fits(&filling.parameters[*index])?,
                HoleOf::Local(name) => {
                    match filling.locals.iter().find(|(local, _)| local == name) {
                        Some((_, new)) => format!("${new}"),
                        None => continue,
                    }
                }
                HoleOf::Relative(relative) => match self.relative(*relative, place)? {
                    Some(class) => class,
                    None => continue,
                },
                HoleOf::Named {
                    path,
                    anchor,
                    kind,
                    fqn,
                } => match self.named(place, path, *anchor, *kind, fqn.as_ref())? {
                    Some(name) => name,
                    None => continue,
                },
            };
            edits.push((hole.range, text));
        }
        for margin in &code.margins {
            let inside = range.start() < margin.start() && margin.start() < range.end();
            if !inside || instead.iter().any(|(over, _)| over.contains_range(*margin)) {
                continue;
            }
            // A line further out than the code is has less to take off.
            let blank = code.slice(*margin);
            let shared = blank
                .bytes()
                .zip(plan.depth.bytes())
                .take_while(|(has, takes)| has == takes)
                .count();
            edits.push((*margin, format!("{indent}{}", &blank[shared..])));
        }
        edits.sort_by_key(|(range, _)| range.start());
        let mut out = String::new();
        let mut at = range.start();
        for (over, text) in edits {
            out.push_str(code.slice(TextRange::new(at, over.start())));
            out.push_str(&text);
            at = over.end();
        }
        out.push_str(code.slice(TextRange::new(at, range.end())));
        Ok(out)
    }

    /// `self`, `static` or `parent` as this place writes it. Nothing where it is the same word.
    fn relative(
        &mut self,
        relative: RelativeTy,
        place: &CallPlace,
    ) -> Result<Option<String>, Refused> {
        let on_the_same = match &place.on {
            CalledOn::Relative(_) => true,
            CalledOn::Object { value, .. } => value.shape == Shape::This,
            CalledOn::Nobody => false,
        };
        let is_at_home = self.is_at_home(place);
        match relative {
            RelativeTy::SelfTy | RelativeTy::Parent if is_at_home => Ok(None),
            RelativeTy::Static if is_at_home && on_the_same => Ok(None),
            RelativeTy::SelfTy => match &self.plan.container {
                Some(class) if !class.as_str().contains('@') => {
                    Ok(Some(self.names.written(class.as_str())))
                }
                _ => Err("Its class has no name to write here.".into()),
            },
            RelativeTy::Static => Err("`static` in its body is the class it was called on.".into()),
            RelativeTy::Parent => Err("`parent` in its body is its own class's.".into()),
        }
    }

    /// A name as this place writes it. Nothing where it means the same as it is.
    fn named(
        &mut self,
        place: &CallPlace,
        path: &Name,
        anchor: NameAnchor,
        kind: ImportKind,
        fqn: Option<&Name>,
    ) -> Result<Option<String>, Refused> {
        let is_home = self.view.current_file_id() == Some(self.plan.file);
        let here = self
            .view
            .resolve_name(place.range.start(), path.as_str(), anchor, kind)
            .map(|location| location.fqn);
        let is_short = !path.as_str().contains('\\');
        match (fqn, kind) {
            (Some(fqn), _) if here.as_ref() == Some(fqn) => Ok(None),
            (Some(fqn), ImportKind::ClassLike) => Ok(Some(self.names.written(fqn.as_str()))),
            (Some(fqn), _) => Ok(Some(format!("\\{fqn}"))),
            (None, _) if is_home => Ok(None),
            // PHP looks for a function and a constant in the global namespace last.
            (None, ImportKind::Function | ImportKind::Constant) if is_short && here.is_none() => {
                Ok(None)
            }
            (None, _) => Err(format!("Its body names `{path}`, which nothing declares.")),
        }
    }
}
