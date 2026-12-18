use mago_span::HasSpan as _;
use mago_syntax::error::ParseError;
use phrost_model::TextRange;

/// One syntax error, detached from the parser's types.
///
/// A phrost value rather than a re-export: the diagnostics layer must be able to report syntax
/// errors without being allowed to name a mago type. The message is rendered eagerly because
/// errors are rare, and keeping one alive would tie the diagnostic to the parse arena's lifetime.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SyntaxError {
    pub message: String,
    pub range: TextRange,
}

impl SyntaxError {
    pub(crate) fn from_parse_error(error: &ParseError, source: &str) -> Self {
        Self {
            message: Self::heredoc_indentation(error, source).unwrap_or_else(|| error.to_string()),
            range: crate::text_range(error.span()),
        }
    }

    /// What PHP says about a heredoc body line indented unlike its closing marker, where mago says
    /// "Unexpected token".
    ///
    /// mago 1.63 started refusing those lines in its lexer, which is right -- `php -l` refuses them
    /// too -- and words it as a stray byte: `` Unexpected token `` (0x09) `` for a tab where the marker
    /// is indented with spaces, `` Unexpected token `l` `` for the first letter of a line indented
    /// less than the marker. PHP 8.4.25 says, for the same four files: a space or tab where the
    /// marker has the other is `Invalid indentation - tabs and spaces cannot be mixed`, and anything
    /// else is `Invalid body indentation level`. The marker's own width, which PHP adds, is not in
    /// the error, so it is left out rather than guessed.
    ///
    /// Recognised by where the byte sits: only spaces and tabs before it on its line, and a `<<<`
    /// somewhere above. The lexer's other refusals of a byte are a digit inside an octal literal
    /// and what follows `__halt_compiler`, neither of which starts a line inside a heredoc.
    fn heredoc_indentation(error: &ParseError, source: &str) -> Option<String> {
        let ParseError::SyntaxError(mago_syntax::error::SyntaxError::UnexpectedToken(
            _,
            byte,
            position,
        )) = error
        else {
            return None;
        };
        let at = usize::try_from(position.offset).ok()?;
        let before = source.get(..at)?;
        let line = &before[before.rfind('\n').map_or(0, |newline| newline + 1)..];
        if !line.bytes().all(|written| matches!(written, b' ' | b'\t')) || !before.contains("<<<") {
            return None;
        }
        Some(match byte {
            b' ' | b'\t' => "Invalid indentation - tabs and spaces cannot be mixed".to_owned(),
            _ => "Invalid body indentation level".to_owned(),
        })
    }
}
