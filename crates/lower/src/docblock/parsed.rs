//! A docblock parsed once per file, however many readers ask about its tags.
//!
//! A declaration's docblock is read by a dozen readers -- its `@param`s one parameter at a time,
//! `@param-out`, a callback's signature, `@return`, `@throws`, `@template`, a class's aliases,
//! mixins and members -- and each used to parse the whole comment for itself. On a Drupal checkout
//! the phpdoc parser was a tenth of a cold start, and the lexer's buffer refill the single hottest
//! frame in the program.
//!
//! The parse lives in the file's own arena, so it is freed with the tree it was read beside and
//! costs nothing past the file. A reader that rewrites the text first -- `@return array { ... }`
//! hash notation, `@var` spelled as an annotation -- is a different document and parses its own.

use std::cell::RefCell;

use mago_allocator::Arena as _;
use mago_phpdoc_syntax::{cst::Document, parser::PHPDocParser};
use phrost_model::TextSize;
use phrost_syntax::Docblock;

use crate::lowerer::Lowerer;

/// The documents of one file, ordered by where each docblock starts.
///
/// A sorted vector rather than a map: a file holds tens of docblocks, met roughly in order.
#[derive(Default)]
pub(crate) struct Documents<'p>(RefCell<Vec<(TextSize, &'p Document<'p>)>>);

impl<'p> Lowerer<'_, 'p> {
    /// The parse of `docblock`, as written.
    ///
    /// The same document for every caller, so a reader owns the question it asks of the tags and
    /// nothing else.
    pub(crate) fn document_of(&self, docblock: &Docblock<'p>) -> &'p Document<'p> {
        let start = docblock.range.start();
        let mut documents = self.documents.0.borrow_mut();
        let at = match documents.binary_search_by_key(&start, |(at, _)| *at) {
            Ok(found) => return documents[found].1,
            Err(at) => at,
        };
        let arena = self.parsed_arena();
        // The comment's text is already in the arena, since the tree's source is, so nothing is
        // copied. A synthetic file id: the parser stamps spans with it and every reader rebases
        // them onto the file.
        let document: &'p Document<'p> = arena.alloc(PHPDocParser::parse(
            arena,
            mago_database::file::FileId::new(b"docblock"),
            docblock.text.as_bytes(),
        ));
        documents.insert(at, (start, document));
        document
    }

    /// The parse of a docblock's text as a reader rewrote it, in the file's arena.
    ///
    /// Not shared, because nobody else reads that text. The rewrites keep every span where it was,
    /// so the reader rebases them as it would the written comment's.
    pub(crate) fn document_of_rewritten(&self, text: &str) -> &'p Document<'p> {
        let arena = self.parsed_arena();
        let content = arena.alloc_slice_copy(text.as_bytes());
        arena.alloc(PHPDocParser::parse(
            arena,
            mago_database::file::FileId::new(b"docblock"),
            content,
        ))
    }
}
