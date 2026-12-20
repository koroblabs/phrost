use crate::view::IndexView;

fn said(declared: &str, given: &str) -> String {
    IndexView::given_against(declared, given.to_owned())
}

/// The shape that asked for this: an option list declared with plain strings, and a constant whose
/// numeric-string keys PHP stores as integers. The `int` key is the mismatch; the refinements were
/// four words in the way of seeing it.
#[test]
fn a_plain_declaration_reads_the_given_side_without_refinements() {
    assert_eq!(
        said(
            "array<string, string>",
            "array<non-falsy-string, non-falsy-string>|array<int, non-falsy-string>",
        ),
        "array<string, string>|array<int, string>"
    );
    assert_eq!(said("int", "non-falsy-string"), "string");
    assert_eq!(
        said("string", "Img|non-falsy-string|null"),
        "Img|string|null"
    );
    assert_eq!(said("array", "int<1, max>|positive-int"), "int");
    assert_eq!(said("string", "non-empty-list<int>"), "list<int>");
}

/// An operand that only differed by its refinement is written once.
#[test]
fn operands_the_refinement_kept_apart_are_written_once() {
    assert_eq!(said("int", "non-empty-string|numeric-string"), "string");
    assert_eq!(said("int", "non-negative-int|string"), "int|string");
}

/// Where the declaration asks for a refinement, it may be the whole of the difference, so the
/// given side keeps every word.
#[test]
fn a_refined_declaration_keeps_the_given_side_exact() {
    assert_eq!(
        said("non-falsy-string", "non-empty-string"),
        "non-empty-string"
    );
    assert_eq!(
        said(
            "array<positive-int, string>",
            "array<int, non-falsy-string>"
        ),
        "array<int, non-falsy-string>"
    );
}

/// A refinement's name inside a longer word, or quoted as a shape key, is not one.
#[test]
fn only_whole_words_outside_quotes_are_refinements() {
    assert_eq!(said("int", "class-string<Foo>"), "class-string<Foo>");
    assert_eq!(
        said("int", "Acme\\non-empty-string"),
        "Acme\\non-empty-string"
    );
    assert_eq!(
        said("int", "array{'non-empty-string': non-empty-string}"),
        "array{'non-empty-string': string}"
    );
}
