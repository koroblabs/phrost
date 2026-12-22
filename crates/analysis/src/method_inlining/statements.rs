//! A whole body where the statement that called it was.

use phrost_model::{Name, TextRange, TextSize};
use phrost_view::inlined::{CallPlace, Effect, HandsBack, Shape, Slot, Taken};

use super::{
    fills::{Fill, Given, keeps_the_order},
    written::{Done, Filled, Filling, Refused, Writer},
};
use crate::variable_names::is_a_name;

impl Writer<'_, '_> {
    /// The whole body where the call's statement was, with a variable above it for each value that
    /// cannot go straight in.
    pub(super) fn as_statements(
        &mut self,
        place: &CallPlace,
        fills: &[Fill<'_>],
    ) -> Result<Done, Refused> {
        let method = &self.plan.method;
        let statement = place
            .statement
            .as_ref()
            .ok_or("This call is a part of something larger.")?;
        match (&method.hands_back, &statement.takes) {
            (HandsBack::Nothing, Taken::Dropped)
            | (HandsBack::Anywhere, Taken::Returned)
            | (HandsBack::AtTheEnd { .. }, Taken::Dropped | Taken::Returned) => {}
            (HandsBack::AtTheEnd { .. }, Taken::Assigned { is_plain: true, .. }) => {}
            (HandsBack::AtTheEnd { .. }, _) => {
                return Err("What this call is assigned to does something of its own.".into());
            }
            (HandsBack::Nothing, _) => {
                return Err("It returns nothing, and this call takes what it returns.".into());
            }
            (HandsBack::Anywhere, _) => {
                return Err(
                    "It returns from several places, which only a call that is itself returned \
                     can hold."
                        .into(),
                );
            }
        }

        let result = self.takes_the_result(place, fills);
        let mut taken: Vec<String> = place
            .names
            .iter()
            .chain(&method.names_inside)
            .map(|name| name.as_str().to_owned())
            .collect();
        taken.extend(result.iter().map(|(_, target)| target.clone()));
        let own = || {
            let parameters = method.parameters.iter().map(|one| &one.name);
            parameters.chain(&method.locals)
        };
        // A name in use here, or one the body already has for something else.
        let mut fresh = |wanted: &str, is_its_own: bool| -> String {
            let name = std::iter::once(wanted.to_owned())
                .chain((2..).map(|nth| format!("{wanted}{nth}")))
                .find(|name| {
                    let renamed = !is_its_own || name != wanted;
                    !taken.contains(name) && !(renamed && own().any(|one| one.as_str() == name))
                })
                .unwrap_or_else(|| wanted.to_owned());
            taken.push(name.clone());
            name
        };
        let mut locals: Vec<(Name, String)> = Vec::new();
        for local in &method.locals {
            let name = match &result {
                Some((one, target)) if one == local => target.clone(),
                _ => fresh(local.as_str(), true),
            };
            locals.push((local.clone(), name));
        }

        let unsettled = |fill: &Fill<'_>| match &fill.given {
            Given::Passed(value) => match value.shape {
                Shape::This | Shape::Variable => false,
                _ => !value.is_settled || value.effect != Effect::Nothing,
            },
            Given::Text(_) => false,
        };
        let writes = fills.iter().any(
            |fill| matches!(&fill.given, Given::Passed(value) if value.effect == Effect::Writes),
        );
        let needs_a_name: Vec<bool> = fills
            .iter()
            .map(|fill| self.stands_directly(fill, true).is_err())
            .collect();
        // Evaluated in order, so where one waits for its turn above, the others do as well.
        let in_order = needs_a_name.contains(&true) || keeps_the_order(fills).is_err();
        let mut above: Vec<String> = Vec::new();
        let mut filled: Vec<Filled> = Vec::new();
        let mut after_reads = 0;
        for (index, (fill, needs)) in fills.iter().zip(&needs_a_name).enumerate() {
            let value = self.value_of(&fill.given);
            let is_this = matches!(value.shape, Shape::This);
            let is_passed = matches!(&fill.given, Given::Passed(_));
            let becomes = result
                .as_ref()
                .filter(|(one, _)| index > 0 && method.parameters[index - 1].name == *one);
            let bound = *needs
                || (in_order && unsettled(fill))
                || (writes && is_passed && !is_this)
                || becomes.is_some();
            if !bound || is_this {
                after_reads += usize::from(fill.runs_after_a_read());
                filled.push(value);
                continue;
            }
            let written = Slot::Open
                .written(value.shape, &value.text)
                .unwrap_or_default();
            if fill.uses.is_empty() && becomes.is_none() {
                if unsettled(fill) {
                    above.push(format!("{written};"));
                }
                filled.push(value);
                continue;
            }
            let name = match becomes {
                Some((_, target)) => target.clone(),
                None => fresh(&fill.name, index > 0),
            };
            if !is_a_name(&name) {
                return Err("There is no name to give a value this needs twice.".into());
            }
            let variable = format!("${name}");
            // `$text = $this->trimmed($text);` already holds it.
            if value.text != variable {
                above.push(format!("{variable} = {written};"));
            }
            filled.push(Filled {
                text: variable,
                shape: Shape::Variable,
            });
        }

        let whole = method.code.range;
        let mut instead: Vec<(TextRange, String)> = Vec::new();
        let mut statements = method.statements + above.len();
        if let HandsBack::AtTheEnd {
            statement: ending,
            value,
            effect,
            ..
        } = &method.hands_back
        {
            let before_the_value = TextRange::new(ending.start(), value.start());
            let is_dropped = statement.takes == Taken::Dropped && *effect == Effect::Nothing;
            match &statement.takes {
                _ if is_dropped || result.is_some() => {
                    let code = method
                        .code
                        .slice(TextRange::new(whole.start(), ending.start()));
                    let kept = TextSize::of(code.trim_end());
                    instead.push((
                        TextRange::new(whole.start() + kept, ending.end()),
                        String::new(),
                    ));
                    statements -= 1;
                }
                Taken::Returned => {}
                Taken::Dropped => instead.push((before_the_value, String::new())),
                Taken::Assigned { target, .. } => {
                    if method.code.slice(*value).split_whitespace().any(|word| {
                        ["and", "or", "xor"]
                            .iter()
                            .any(|low| word.eq_ignore_ascii_case(low))
                    }) {
                        return Err("What it returns binds looser than an assignment.".into());
                    }
                    instead.push((before_the_value, format!("{} = ", self.text_at(*target))));
                }
            }
        }
        if statements == 0 {
            return Err("Nothing would be left of this statement.".into());
        }
        let has_comments = ["//", "#"]
            .iter()
            .any(|opens| method.code.text.contains(opens));
        if !statement.makes_room && (statements > 1 || has_comments) {
            return Err(
                "Several statements would stand here, and there is only room for one.".into(),
            );
        }

        let mut filled = filled.into_iter();
        let filling = Filling {
            this: filled.next().ok_or("This call is on nothing.")?,
            parameters: filled.collect(),
            locals,
        };
        let indent = statement.indent.clone();
        let body = self.written(whole, place, &filling, &instead, &indent)?;
        let mut lines = above;
        if !body.trim().is_empty() {
            // A body that begins with what was taken out of it begins with the blank after.
            lines.push(body.trim_start().to_owned());
        }
        self.after_reads += after_reads;
        Ok(Done {
            range: statement.range,
            text: lines.join(&format!("\n{indent}")),
            shape: Shape::Loose,
        })
    }

    /// The variable of the body that can be the one the call is assigned to from the start, and
    /// what that is called: `$total = 0; ...; return $total;` into `$sum = $this->total();`.
    pub(super) fn takes_the_result(
        &self,
        place: &CallPlace,
        fills: &[Fill<'_>],
    ) -> Option<(Name, String)> {
        let method = &self.plan.method;
        let statement = place.statement.as_ref()?;
        let (
            HandsBack::AtTheEnd {
                variable: Some(own),
                ..
            },
            Taken::Assigned {
                variable: Some(target),
                ..
            },
        ) = (&method.hands_back, &statement.takes)
        else {
            return None;
        };
        // A `try` around it would show a value half made.
        if statement.is_tried || method.statements == 1 || method.names_inside.contains(target) {
            return None;
        }
        let parameter = method.parameters.iter().position(|one| one.name == *own);
        if parameter.is_none() && !method.locals.contains(own) {
            return None;
        }
        let is_read = fills.iter().enumerate().any(|(index, fill)| {
            let Given::Passed(value) = &fill.given else {
                return false;
            };
            let is_its_own = parameter.is_some_and(|at| at + 1 == index);
            value.names.contains(target) && !is_its_own
        });
        (!is_read).then(|| (own.clone(), target.as_str().to_owned()))
    }
}
