use super::*;

fn at(source: &str) -> CompletionContext {
    // The cursor is wherever the marker is; the marker is not part of the text.
    let offset = source.find('|').expect("the test marks a cursor with |");
    let text = source.replace('|', "");
    CompletionContext::at(&text, TextSize::from(offset as u32)).expect("in range")
}

/// The receiver of a member request, rendered as `root->step->step`.
fn receiver(source: &str) -> String {
    let receiver = match at(source) {
        CompletionContext::Member { receiver, .. }
        | CompletionContext::StaticMember { receiver, .. } => receiver,
        other => panic!("not a member request: {other:?}"),
    };

    let mut out = match &receiver.root {
        ReceiverRoot::This => "<this>".to_owned(),
        ReceiverRoot::SelfClass => "<self>".to_owned(),
        ReceiverRoot::Parent => "<parent>".to_owned(),
        ReceiverRoot::Local(name) => format!("${name}"),
        ReceiverRoot::Class(name) => name.clone(),
        ReceiverRoot::Function { name, arguments } => {
            format!("{name}({})", arguments.join(", "))
        }
        ReceiverRoot::Unknown => "<unreadable>".to_owned(),
    };
    for step in &receiver.steps {
        out.push_str(&match step {
            ReceiverStep::Member {
                name,
                kind: StepKind::Property,
                ..
            } => format!("->${name}"),
            ReceiverStep::Member {
                name,
                kind: StepKind::StaticProperty,
                ..
            } => format!("::${name}"),
            ReceiverStep::Member {
                name,
                kind: StepKind::Constant,
                ..
            } => format!("::{name}"),
            // The arguments are rendered because they are part of what the step means: two calls
            // written with different ones can reach two different classes.
            ReceiverStep::Member {
                name,
                kind: StepKind::MethodReturn,
                arguments,
            } => format!(
                "->{name}({})",
                arguments
                    .iter()
                    .map(|argument| match argument {
                        Some(written) => format!("'{written}'"),
                        None => "?".to_owned(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ReceiverStep::Invoked => "()".to_owned(),
            ReceiverStep::Element(Some(ScannedKey::Literal(key))) => format!("[{key}]"),
            ReceiverStep::Element(Some(ScannedKey::Variable(name))) => format!("[${name}]"),
            ReceiverStep::Element(None) => "[?]".to_owned(),
        });
    }
    out
}

#[test]
fn the_prefix_is_what_has_been_typed_after_the_operator() {
    assert_eq!(at("<?php $this->fi|").prefix(), "fi");
    assert_eq!(at("<?php Repo::|").prefix(), "");
    assert_eq!(at("<?php App\\Re|").prefix(), "App\\Re");
}

#[test]
fn this_self_static_and_parent_are_read_as_the_class_they_mean() {
    assert_eq!(receiver("<?php $this->fi|"), "<this>");
    assert_eq!(receiver("<?php self::fi|"), "<self>");
    assert_eq!(receiver("<?php static::fi|"), "<this>");
    assert_eq!(receiver("<?php parent::fi|"), "<parent>");
}

#[test]
fn a_nullsafe_arrow_is_stripped_before_the_plain_one() {
    // `?->` ends in `->`, so stripping the plain arrow first leaves a stray `?` and the receiver
    // becomes unreadable. This exact order bug cost a previous version every nullsafe feature.
    assert_eq!(receiver("<?php $this?->fi|"), "<this>");
    assert_eq!(receiver("<?php $this->repo?->fi|"), "<this>->$repo");
}

#[test]
fn a_property_chain_is_read_step_by_step() {
    // The reason this is a chain and not a single token: reading only `repo` and looking it up as
    // a class name happens to work whenever a class shares the property's name, and is wrong the
    // rest of the time. Class names are matched case-insensitively, so it works often enough to
    // look correct.
    assert_eq!(receiver("<?php $this->repo->fi|"), "<this>->$repo");
    assert_eq!(receiver("<?php $this->a->b->c->fi|"), "<this>->$a->$b->$c");
}

#[test]
fn a_calls_result_is_a_step_of_its_own_kind() {
    assert_eq!(receiver("<?php $this->find()->fi|"), "<this>->find()");
    assert_eq!(
        receiver("<?php $this->repo->find(1)->na|"),
        "<this>->$repo->find(?)"
    );
}

/// The strings and class names, because for some methods an argument *is* part of the type.
/// Everything else is a slot this cannot read, which is a `?` and not a guess.
#[test]
fn the_arguments_a_call_was_written_with_are_read() {
    assert_eq!(
        receiver("<?php $this->get(Repo::class)->na|"),
        "<this>->get('Repo')"
    );
    assert_eq!(
        receiver("<?php $this->getStorage('node')->na|"),
        "<this>->getStorage('node')"
    );
    assert_eq!(
        receiver("<?php $this->get(\\App\\Repo::class)->na|"),
        "<this>->get('App\\Repo')"
    );
    assert_eq!(
        receiver("<?php $this->find($id, 'node')->na|"),
        "<this>->find(?, 'node')"
    );
}

/// Nesting and quotes are stepped over, because a comma inside either belongs to it.
#[test]
fn a_comma_inside_a_call_or_a_string_does_not_split_the_list() {
    assert_eq!(
        receiver("<?php $this->find(inner($x), 2)->na|"),
        "<this>->find(?, ?)"
    );
    assert_eq!(
        receiver("<?php $this->find('a, b')->na|"),
        "<this>->find('a, b')"
    );
}

/// A named argument moves what the positions mean, so none of them is read: guessing which slot
/// a contract meant is worse than saying nothing.
#[test]
fn a_named_argument_makes_the_whole_list_unreadable() {
    assert_eq!(
        receiver("<?php $this->get(id: Repo::class)->na|"),
        "<this>->get()"
    );
}

#[test]
fn a_variable_and_a_class_are_told_apart_by_the_dollar() {
    assert_eq!(receiver("<?php $repo->fi|"), "$repo");
    assert_eq!(receiver("<?php Repo::fi|"), "Repo");
    assert_eq!(receiver("<?php $repo::fi|"), "$repo");
}

/// A leading separator is part of the name and is kept.
///
/// This line used to assert the opposite -- that `\App\Repo::` reads as `App\Repo` -- which
/// pinned the bug rather than a rule: the separator is what makes the name absolute, and without
/// it `\Drupal` inside `namespace Drupal\app_core;` resolves as `Drupal\app_core\Drupal` and is
/// nothing at all. Completion after `\Drupal::` offered nothing on a real project, at 256 sites
/// of its own code, while `Drupal::` reached through an import offered every service.
#[test]
fn a_leading_separator_belongs_to_the_name() {
    assert_eq!(receiver("<?php \\App\\Repo::fi|"), "\\App\\Repo");
    assert_eq!(receiver("<?php \\Drupal::se|"), "\\Drupal");
    assert_eq!(receiver("<?php App\\Repo::fi|"), "App\\Repo");
}

/// A parenthesised `new` names its own class.
#[test]
fn a_new_expression_is_a_receiver_and_other_parentheses_are_not() {
    assert_eq!(receiver("<?php (new Repo())->fi|"), "Repo");
    assert_eq!(receiver("<?php (new Repo)->fi|"), "Repo");
    assert_eq!(
        receiver("<?php (new \\App\\Repo($a, $b))->fi|"),
        "\\App\\Repo"
    );
    assert_eq!(receiver("<?php (new Repo())->one()->fi|"), "Repo->one()");
    // The guesses this scanner refuses: a class named by a variable, an anonymous class, and a
    // parenthesised expression that is not an instantiation at all.
    assert_eq!(receiver("<?php (new $class())->fi|"), "<unreadable>");
    assert_eq!(receiver("<?php (new class { })->fi|"), "<unreadable>");
    assert_eq!(receiver("<?php (fn () => $x)->ca|"), "\\Closure");
    assert_eq!(
        receiver("<?php (static function () { return 1; })->bi|"),
        "\\Closure"
    );
    assert_eq!(receiver("<?php (fn&() => $x)->ca|"), "\\Closure");
    assert_eq!(receiver("<?php (fnord())->ca|"), "fnord()");
}

#[test]
fn a_static_call_can_start_a_chain() {
    assert_eq!(receiver("<?php Factory::make()->fi|"), "Factory->make()");
}

#[test]
fn a_subscript_asks_for_a_key() {
    assert!(matches!(
        at("<?php $row[|"),
        CompletionContext::Key { quoted: false, .. }
    ));
    assert!(matches!(
        at("<?php $row['|"),
        CompletionContext::Key { quoted: true, .. }
    ));
    assert_eq!(at("<?php $row['ap|").prefix(), "ap");
}

#[test]
fn a_subscript_is_a_step_carrying_the_key_when_one_was_written() {
    assert_eq!(receiver("<?php $items[0]->fi|"), "$items[0]");
    assert_eq!(receiver("<?php $row['first']->fi|"), "$row[first]");
    assert_eq!(receiver(r#"<?php $row["first"]->fi|"#), "$row[first]");
    // A variable key names no *field* and still identifies the slot: `$row[$key]` read twice
    // is the same element, which is what lets a guard written about it narrow the read below.
    // The two readings are kept apart downstream -- `ChainKey::literal` is what a shape's keys
    // are looked up with, and a variable answers `None` there.
    assert_eq!(receiver("<?php $row[$key]->fi|"), "$row[$key]");
    // Anything else is a slot this scanner cannot identify, and says so.
    assert_eq!(receiver("<?php $row[self::KEY]->fi|"), "$row[?]");
    assert_eq!(receiver("<?php $row[$a->b]->fi|"), "$row[?]");
}

#[test]
fn subscripts_stack_and_apply_to_the_step_they_are_written_on() {
    assert_eq!(receiver("<?php $grid[0][1]->fi|"), "$grid[0][1]");
    assert_eq!(receiver("<?php $this->rows['a']->fi|"), "<this>->$rows[a]");
    assert_eq!(receiver("<?php $repo->all()[0]->fi|"), "$repo->all()[0]");
    assert_eq!(
        receiver("<?php $this->map['a'][0]->name|"),
        "<this>->$map[a][0]"
    );
}

/// A free function's result is a root of its own: the name is in a different table from every
/// other root, and what it gives back takes a lookup rather than a class the characters name.
#[test]
fn a_function_call_is_a_root_with_its_arguments() {
    assert_eq!(receiver("<?php helper()->fi|"), "helper()");
    assert_eq!(receiver("<?php reset($rows)->fi|"), "reset($rows)");
    assert_eq!(
        receiver("<?php \\Acme\\make(1, $x)->fi|"),
        "\\Acme\\make(1, $x)"
    );
    // The steps after it are read as they are for any other root, subscripts included: an
    // element of a call's result used to be unreadable because the call was.
    assert_eq!(
        receiver("<?php current($rows)->row->fi|"),
        "current($rows)->$row"
    );
    assert_eq!(receiver("<?php helper()[0]->fi|"), "helper()[0]");
}

#[test]
fn what_this_scanner_cannot_read_it_says_so_about() {
    // Each of these has a type in principle and none of it is in the characters before the
    // cursor. Offering the enclosing class's members instead is the guess worth avoiding.

    // A callable held in an element: the `(...)` belongs to the element, not to the name.
    assert_eq!(receiver("<?php $handlers['a']()->fi|"), "<unreadable>");
    assert_eq!(receiver("<?php 'text'->fi|"), "<unreadable>");
}

/// A parenthesised expression is read by reading what is inside it.
///
/// `($this->repo)->` was one of the refusals above for as long as every parenthesis that was
/// not a `new` was one. It is not a guess: unlike the rest of this walk's input the text inside
/// the brackets is a *complete* expression, and reading it is the same walk again.
#[test]
fn a_parenthesised_expression_is_read_by_reading_inside_it() {
    assert_eq!(receiver("<?php ($this->repo)->fi|"), "<this>->$repo");
    assert_eq!(receiver("<?php ($repo)->fi|"), "$repo");
    assert_eq!(receiver("<?php (clone $repo)->fi|"), "$repo");
    assert_eq!(receiver("<?php (self::of($id))->fi|"), "<self>->of(?)");
    // PHP 8.5's pipe belongs here too -- its value is the call it makes, which is what reading
    // right to left reaches with nothing about the pipe to know -- and cannot be written in
    // this test: the helper takes the first `|` for the cursor, and `|>` holds one. It is
    // pinned in the completion fixtures instead.
    //
    // And what is applied to the brackets afterwards belongs to the same chain.
    assert_eq!(
        receiver("<?php ($this->repo)->one()->fi|"),
        "<this>->$repo->one()"
    );
    assert_eq!(receiver("<?php ($this->rows)[0]->fi|"), "<this>->$rows[0]");
}

/// What stays refused, because the value is not the trailing operand.
#[test]
fn a_parenthesised_expression_whose_value_is_not_its_last_operand_is_refused() {
    // A choice, in all three spellings: the honest answer is a union and this vocabulary has
    // one slot. A `?->` inside is not one of them.
    assert_eq!(receiver("<?php ($repo ?? $other)->fi|"), "<unreadable>");
    assert_eq!(receiver("<?php ($repo ?: $other)->fi|"), "<unreadable>");
    assert_eq!(
        receiver("<?php ($cond ? $repo : $other)->fi|"),
        "<unreadable>"
    );
    assert_eq!(receiver("<?php ($this?->repo)->fi|"), "<this>->$repo");
    // A closure is a `Closure`, not the expression it returns -- and so it is read as one.
    assert_eq!(receiver("<?php (fn () => $repo)->fi|"), "\\Closure");
    // `new $class()` names the class the *variable* holds, which is why the reader above
    // refuses it -- falling through to this walk would read it as invoking a local.
    assert_eq!(receiver("<?php (new $class())->fi|"), "<unreadable>");
    assert_eq!(receiver("<?php (new class { })->fi|"), "<unreadable>");
}

#[test]
fn a_bare_prefix_asks_for_a_name() {
    assert_eq!(
        at("<?php $x = Re|"),
        CompletionContext::Name {
            prefix: "Re".to_owned(),
            place: NamePlace::Anywhere,
        }
    );
}

#[test]
fn what_stands_before_a_name_says_what_else_may_go_there() {
    let place = |source| match at(source) {
        CompletionContext::Name { place, .. } => place,
        other => panic!("not a name request: {other:?}"),
    };

    for source in ["<?php find(Re|", "<?php find(1, Re|", "<?php find(1,Re|"] {
        assert_eq!(place(source), NamePlace::Argument, "{source}");
    }
    for source in [
        "<?php re|",
        "<?php $a = 1; re|",
        "<?php class A { pub|",
        "<?php if ($a) { } els|",
    ] {
        assert_eq!(place(source), NamePlace::Statement, "{source}");
    }
    for source in ["<?php find(1 + Re|", "<?php $x = Re|"] {
        assert_eq!(place(source), NamePlace::Anywhere, "{source}");
    }
    for source in ["<?php $x instanceof Re|", "<?php $x InstanceOf Re|"] {
        assert_eq!(place(source), NamePlace::Instanceof, "{source}");
    }
}

/// Where PHP allows a type and nothing else, which is where its own words for one belong.
///
/// The negative half is the load-bearing one: three of these shapes end in the same character
/// as a type position and are not one, and offering `void` in a ternary is the failure this
/// would have.
#[test]
fn a_type_position_is_told_from_the_expression_that_looks_like_one() {
    let place = |source| match at(source) {
        CompletionContext::Name { place, .. } => place,
        other => panic!("not a name request: {other:?}"),
    };

    for (source, expected) in [
        ("<?php function f(): Re|", TypePlace::Return),
        ("<?php function f(): ?Re|", TypePlace::Return),
        ("<?php $g = fn (): Re|", TypePlace::Return),
        ("<?php function f(Re|", TypePlace::Parameter),
        ("<?php function f(int $a, Re|", TypePlace::Parameter),
        ("<?php function f(int|Re|", TypePlace::Parameter),
        (
            "<?php function __construct(private readonly Re|",
            TypePlace::Parameter,
        ),
        ("<?php class A { private Re|", TypePlace::Property),
        ("<?php class A { public readonly Re|", TypePlace::Property),
        ("<?php enum Status: Re|", TypePlace::EnumBacking),
        ("<?php try { } catch (Re|", TypePlace::Catch),
    ] {
        assert_eq!(place(source), NamePlace::Type(expected), "{source}");
    }

    // A colon that introduces no type, a bracket that opens a call rather than a parameter
    // list, and a parameter whose type is already written.
    for source in [
        "<?php $x = $a ? 1 : Re|",
        "<?php f(where: Re|",
        "<?php f(Re|",
        "<?php function f(int $a = Re|",
        "<?php $x = $a | Re|",
    ] {
        assert_ne!(
            std::mem::discriminant(&place(source)),
            std::mem::discriminant(&NamePlace::Type(TypePlace::Return)),
            "{source}"
        );
    }
}

/// Only a class can be built, so only a class is offered -- and only where `new` is a word of
/// its own, which is what keeps `$renew` from reading as one.
#[test]
fn new_is_read_as_the_one_place_a_class_is_the_only_answer() {
    let place = |source| match at(source) {
        CompletionContext::Name { place, .. } => place,
        other => panic!("not a name request: {other:?}"),
    };

    for source in ["<?php new Re|", "<?php $x = new Re|", "<?php NEW Re|"] {
        assert_eq!(place(source), NamePlace::New, "{source}");
    }
    // A name that merely ends in the word, and the keyword with nothing typed after it yet.
    assert_ne!(place("<?php $x = renew Re|"), NamePlace::New);
    assert_ne!(place("<?php new|"), NamePlace::New);

    assert!(NamePlace::New.accepts(SymbolKind::Class));
    for kind in [
        SymbolKind::Interface,
        SymbolKind::Trait,
        SymbolKind::Enum,
        SymbolKind::Function,
        SymbolKind::Constant,
    ] {
        assert!(!NamePlace::New.accepts(kind), "{kind:?}");
        assert!(NamePlace::Anywhere.accepts(kind), "{kind:?}");
    }
}

#[test]
fn a_use_line_asks_for_a_path_to_import() {
    assert_eq!(
        at("<?php use App\\Re|"),
        CompletionContext::Import {
            prefix: "App\\Re".to_owned()
        }
    );
}

#[test]
fn a_use_inside_a_class_is_still_an_import_line() {
    // It imports a trait rather than a class, but what is being asked for is the same: a path.
    assert_eq!(
        at("<?php class C { use App\\Ti| }"),
        CompletionContext::Import {
            prefix: "App\\Ti".to_owned()
        }
    );
}

#[test]
fn what_is_replaced_is_everything_already_typed() {
    // The bug this pins: a client works the range out from its own idea of a word, which for
    // `\App\Nested\Rep` is `Rep` -- so replacing only that with the qualified name it was
    // offered leaves `\App\Nested\App\Nested\Repo` in the file.
    let replaced = |source: &str| {
        let offset = source.find('|').expect("the test marks a cursor with |");
        let text = source.replace('|', "");
        let at = TextSize::from(offset as u32);
        let range = CompletionContext::at(&text, at)
            .expect("in range")
            .replaced(at);
        text[usize::from(range.start())..usize::from(range.end())].to_owned()
    };

    assert_eq!(replaced("<?php new Rep|"), "Rep");
    assert_eq!(
        replaced("<?php new \\App\\Nested\\Rep|"),
        "\\App\\Nested\\Rep"
    );
    assert_eq!(
        replaced("<?php /** @var \\App\\Nested\\Rep| */"),
        "\\App\\Nested\\Rep"
    );
    assert_eq!(replaced("<?php use App\\Nes|"), "App\\Nes");
    // A member has no separators of its own, and a variable's sigil is part of what is offered.
    assert_eq!(replaced("<?php $this->fi|"), "fi");
    assert_eq!(replaced("<?php $ap|"), "$ap");
}

#[test]
fn a_bracket_inside_a_string_argument_is_text() {
    assert_eq!(
        receiver("<?php $out->write('dump([')->in|"),
        "$out->write('dump([')"
    );
    // Read past, though not as a literal: an escaped quote is text this reader does not unescape.
    assert_eq!(
        receiver("<?php $out->write('it\\'s (')->in|"),
        "$out->write(?)"
    );
    assert_eq!(receiver("<?php $rows['a]']->na|"), "$rows[a]]");
    // A quote that never closes is a line still being written, and is not guessed at.
    assert_eq!(receiver("<?php $out->write(dump(')->in|"), "<unreadable>");
}

#[test]
fn a_relative_instantiation_is_read_as_the_class_the_code_runs_as() {
    assert_eq!(receiver("<?php (new static())->fi|"), "<this>");
    assert_eq!(receiver("<?php (new self)->fi|"), "<self>");
    assert_eq!(receiver("<?php (new parent())->fi|"), "<parent>");
    assert_eq!(receiver("<?php new static()->fi|"), "<this>");
}
