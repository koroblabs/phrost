//! A conditional `@param-out`: what a by-reference parameter holds once the call returns, picked
//! by the arguments -- `ContractData::WrittenBack`.
//!
//! `preg_match()` is the shape. Its `$matches` holds strings, offset pairs or nulls according to
//! the flags the call passed, and the stub says so with the same chain of tests a conditional
//! return is written with. The links are read by the same walk, so the two cannot come to read a
//! test differently.

use mago_allocator::{Arena as _, LocalArena};
use mago_phpdoc_syntax::PHPDocParser;
use mago_syntax::cst::FunctionLikeParameterList;

use crate::lowerer::Lowerer;

use super::DocTag;
use super::contract::as_conditional;

impl Lowerer<'_, '_> {
    /// The first by-reference parameter whose `@param-out` is a conditional a call can settle.
    ///
    /// Gated on the tag's name and on the two markers a conditional cannot be written without, for
    /// the reason `conditional_return` gives: locating the docblock is a lookup and parsing it is
    /// not, and the stubs write a conditional `@param-out` on fewer than twenty functions.
    pub(super) fn written_back(
        &mut self,
        declaration_start: phrost_model::TextSize,
        params: lspkit_arena::IdSlice<phrost_hir::ParamId>,
        written: &FunctionLikeParameterList<'_>,
    ) -> Option<phrost_hir::ContractData> {
        let docblock = self.raw_docblock_before(declaration_start)?;
        if !docblock.text.contains("param-out")
            || !docblock.text.contains(" is ")
            || !docblock.text.contains('?')
        {
            return None;
        }
        let text = docblock.text.to_owned();
        let base = docblock.range.start();
        let by_reference = self
            .builder
            .params_in(params)
            .enumerate()
            .filter(|(_, param)| param.by_reference)
            .map(|(position, param)| (position, param.name.as_str().to_owned()))
            .collect::<Vec<_>>();
        if by_reference.is_empty() {
            return None;
        }
        let arena = LocalArena::new();
        let content = arena.alloc_slice_copy(text.as_bytes());
        let document = PHPDocParser::parse(
            &arena,
            mago_database::file::FileId::new(b"docblock"),
            content,
        );
        let templates = super::template::declared_templates(&document);

        by_reference.into_iter().find_map(|(position, name)| {
            let conditional =
                as_conditional(super::tagged_type_in(&document, DocTag::ParamOut(&name))?)?;
            let chain = self.chain_links(
                &document,
                &text,
                params,
                written,
                conditional,
                base,
                &templates,
                false,
            )?;
            Some(phrost_hir::ContractData::WrittenBack {
                parameter: u16::try_from(position).ok()?,
                cases: chain.cases,
                otherwise: chain.otherwise,
            })
        })
    }
}
