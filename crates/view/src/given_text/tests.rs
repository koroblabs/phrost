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

/// A name past ASCII stands beside the words being looked for, and slicing the text at one of its
/// bytes was a panic that failed the whole file's diagnostics.
#[test]
fn a_name_past_ascii_is_read_by_bytes() {
    assert_eq!(
        said("Café", "Cafénon-empty-string|non-falsy-string"),
        "Cafénon-empty-string|string"
    );
    assert_eq!(
        said("int", "object{prénom: non-falsy-string}"),
        "object{prénom: string}"
    );
}

/// A declaration naming values rather than kinds is one a refinement can be the whole difference
/// from, so the given side keeps it.
#[test]
fn a_literal_or_empty_shape_declaration_keeps_the_given_side_exact() {
    assert_eq!(said("0|null", "positive-int"), "positive-int");
    assert_eq!(said("''", "non-falsy-string"), "non-falsy-string");
    assert_eq!(
        said("array{}", "non-empty-array<int, string>"),
        "non-empty-array<int, string>"
    );
    // A digit inside a name is not a literal, nor is a shape's key.
    assert_eq!(
        said("list{0: string, 1?: string}", "array{0: non-falsy-string}"),
        "array{0: string}"
    );
    assert_eq!(said("Utf8Text", "non-falsy-string"), "string");
}

/// A literal on the given side is not cut at a `|` it holds.
#[test]
fn a_quoted_pipe_is_not_an_operand_separator() {
    assert_eq!(said("int", "'||'|non-falsy-string"), "'||'|string");
}
