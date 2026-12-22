//! What each parameter is at one call, and whether its value can stand where the body reads it.

use phrost_model::Name;
use phrost_view::inlined::{CallPlace, CalledOn, Effect, PassedValue, Reached, Shape, UsedAt};

use super::written::{Refused, Writer};
use crate::variable_names::named_for;

/// What a parameter, or `$this`, is at one call.
#[derive(Clone)]
pub(super) enum Given<'p> {
    Passed(&'p PassedValue),
    /// A default, as it is written.
    Text(&'p str),
}

/// A parameter or `$this` with everything deciding where its value goes.
pub(super) struct Fill<'p> {
    /// What to call a variable holding it.
    pub(super) name: String,
    pub(super) given: Given<'p>,
    pub(super) uses: &'p [UsedAt],
    pub(super) is_changed: bool,
}

/// How long a literal is written out more than once, where a variable could hold it.
const MOST_REPEATED: usize = 24;

impl<'a> Writer<'a, '_> {
    /// What `$this` is at the call, and then each parameter.
    pub(super) fn fills<'p>(&self, place: &'p CallPlace) -> Result<Vec<Fill<'p>>, Refused>
    where
        'a: 'p,
    {
        let plan = self.plan;
        let mut out = vec![Fill {
            name: plan
                .container
                .as_ref()
                .and_then(|class| named_for(class.as_str()))
                .unwrap_or_else(|| "object".to_owned()),
            given: match &place.on {
                CalledOn::Object { value, .. } => Given::Passed(value),
                _ => Given::Text("$this"),
            },
            uses: &plan.method.this,
            is_changed: false,
        }];
        if place.arguments.iter().any(|argument| argument.spread) {
            return Err("This call spreads an array over the parameters.".into());
        }
        let positional = place
            .arguments
            .iter()
            .filter(|argument| argument.label.is_none())
            .count();
        if positional > plan.method.parameters.len() {
            return Err("This call passes more than the method takes.".into());
        }
        let mut order: Vec<(usize, Fill<'p>)> = Vec::new();
        for (index, parameter) in plan.method.parameters.iter().enumerate() {
            let at = match index < positional {
                true => Some(index),
                false => place.arguments.iter().position(|argument| {
                    argument.label.as_ref().map(Name::as_str) == Some(parameter.name.as_str())
                }),
            };
            let given = match (at, &parameter.default) {
                (Some(at), _) => Given::Passed(&place.arguments[at].value),
                (None, Some((written, anywhere))) => {
                    if !anywhere && !self.is_at_home(place) {
                        return Err(format!(
                            "The default of `${}` names something, and may mean another thing \
                             here.",
                            parameter.name
                        ));
                    }
                    Given::Text(written)
                }
                (None, None) => {
                    return Err(format!(
                        "This call passes nothing for `${}`.",
                        parameter.name
                    ));
                }
            };
            let fill = Fill {
                name: parameter.name.as_str().to_owned(),
                given,
                uses: &parameter.uses,
                is_changed: parameter.is_changed,
            };
            order.push((index, fill));
        }
        out.extend(order.into_iter().map(|(_, fill)| fill));
        Ok(out)
    }

    /// Whether the value can stand wherever the body reads the parameter, `Err` where nobody but a
    /// variable of its own can hold it. `with_room` says such a variable could be made.
    pub(super) fn stands_directly(&self, fill: &Fill<'_>, with_room: bool) -> Result<(), Refused> {
        let method = &self.plan.method;
        let name = &fill.name;
        if fill.is_changed {
            return Err(format!("Its body writes `${name}`."));
        }
        let filled = self.value_of(&fill.given);
        // A `null` or a `[]` under the name it had says more than one tested where it was read.
        let is_plain = match filled.shape {
            Shape::Atom => {
                filled.text.len() <= MOST_REPEATED
                    && filled
                        .text
                        .starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '\'' | '"'))
            }
            Shape::This | Shape::Variable | Shape::Postfix => true,
            _ => false,
        };
        let is_repeated = with_room && !is_plain && fill.uses.len() > 1;
        let repeated = || Err("It would be written out more than once.".to_owned());
        let Given::Passed(value) = &fill.given else {
            return match is_repeated {
                true => repeated(),
                false => Ok(()),
            };
        };
        let clashes = value
            .names
            .iter()
            .any(|used| used.as_str() != "this" && method.names_inside.contains(used));
        if clashes {
            return Err("A closure in its body has a variable of the same name.".into());
        }
        if matches!(filled.shape, Shape::This | Shape::Variable) {
            return Ok(());
        }
        let is_late = fill.uses.iter().any(|one| one.reached == Reached::Late);
        match value.effect {
            Effect::Nothing if fill.uses.is_empty() => Ok(()),
            Effect::Nothing if is_late && !value.is_settled => Err(format!(
                "The value for `${name}` would be read after something that may change it."
            )),
            Effect::Nothing if is_repeated => repeated(),
            Effect::Nothing => Ok(()),
            Effect::Calls => match fill.uses {
                [one] if one.reached <= Reached::AfterReads => Ok(()),
                [] => Err(format!(
                    "The value for `${name}` calls something, and nothing in the body reads it."
                )),
                [_] => Err(format!(
                    "The value for `${name}` calls something, and would do it after something \
                     else, or not at all."
                )),
                _ => Err(format!(
                    "The value for `${name}` calls something, and would do it more than once."
                )),
            },
            Effect::Writes => Err(format!(
                "The value for `${name}` writes a variable on the way."
            )),
        }
    }
}

impl Fill<'_> {
    /// Whether it calls something, after the body has read a property that may be about to change.
    pub(super) fn runs_after_a_read(&self) -> bool {
        matches!(&self.given, Given::Passed(value) if value.effect == Effect::Calls)
            && self
                .uses
                .iter()
                .any(|one| one.reached == Reached::AfterReads)
    }
}

/// Whether what calls something is still evaluated in the order it was written in.
pub(super) fn keeps_the_order(fills: &[Fill<'_>]) -> Result<(), Refused> {
    let told: Vec<(bool, &[UsedAt])> = fills
        .iter()
        .filter_map(|fill| match &fill.given {
            Given::Passed(value)
                if !value.is_settled && !matches!(value.shape, Shape::This | Shape::Variable) =>
            {
                Some((value.effect != Effect::Nothing, fill.uses))
            }
            Given::Passed(value) if value.effect != Effect::Nothing => Some((true, fill.uses)),
            _ => None,
        })
        .collect();
    let ends = |uses: &[UsedAt]| uses.iter().map(|one| one.at).max();
    let begins = |uses: &[UsedAt]| uses.iter().map(|one| one.at).min();
    let is_kept = told.iter().enumerate().all(|(index, (calls, uses))| {
        told[index + 1..].iter().all(|(others_call, others)| {
            !(*calls || *others_call)
                || match (ends(uses), begins(others)) {
                    (Some(first), Some(second)) => first < second,
                    _ => true,
                }
        })
    });
    match is_kept {
        true => Ok(()),
        false => Err("Its arguments call things, and would do it in another order.".into()),
    }
}
