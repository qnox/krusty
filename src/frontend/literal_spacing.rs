//! Named diagnostics for a literal directly touching a token that requires separation.

use crate::diag::{names, DiagnosticName, Span};
use crate::kotlin_version::KotlinVersion;
use crate::token::{Token, TokenKind};

pub(super) fn collect(source: &str, tokens: &[Token], release: KotlinVersion) -> Vec<SpacingError> {
    if names::TRAILING_WHITESPACE_REQUIRED
        .severity(release)
        .is_none()
    {
        return Vec::new();
    }
    let mut errors = Vec::new();
    let mut tokens = tokens.iter().copied().peekable();
    let mut previous: Option<Piece> = None;
    while let Some(token) = tokens.next() {
        let mut piece = Piece::from_token(source, token);
        if let Some(joined) = tokens
            .peek()
            .and_then(|&next| compound_affix(source, token, next))
        {
            tokens.next();
            piece = joined;
        }
        if let Some(left) = previous.filter(|left| left.span.hi == piece.span.lo) {
            if left.ends_literal && piece.affix {
                errors.push(SpacingError {
                    span: piece.span,
                    name: names::LEADING_WHITESPACE_REQUIRED,
                    message: "At least one leading whitespace is required.",
                });
            }
            if left.affix && piece.starts_literal {
                errors.push(SpacingError {
                    span: left.span,
                    name: names::TRAILING_WHITESPACE_REQUIRED,
                    message: "At least one trailing whitespace is required.",
                });
            }
        }
        previous = Some(piece);
    }
    errors
}

pub(super) struct SpacingError {
    pub(super) span: Span,
    pub(super) name: DiagnosticName,
    pub(super) message: &'static str,
}

#[derive(Clone, Copy)]
struct Piece {
    span: Span,
    starts_literal: bool,
    ends_literal: bool,
    affix: bool,
}

impl Piece {
    fn from_token(source: &str, token: Token) -> Self {
        use TokenKind::*;
        let number = matches!(
            token.kind,
            IntLit | LongLit | UIntLit | ULongLit | DoubleLit | FloatLit
        );
        let whole_literal = number || matches!(token.kind, StringLit | CharLit);
        let span = token.syntactic_span(source);
        Self {
            span,
            starts_literal: whole_literal || matches!(token.kind, TemplateStart | RawTemplateStart),
            ends_literal: whole_literal || token.kind == TemplateEnd,
            affix: number
                || matches!(
                    token.kind,
                    Ident
                        | KwFun
                        | KwClass
                        | KwVal
                        | KwVar
                        | KwReturn
                        | KwIf
                        | KwElse
                        | KwWhen
                        | KwWhile
                        | KwDo
                        | KwFor
                        | KwIn
                        | KwTrue
                        | KwFalse
                        | KwNull
                        | KwPackage
                ),
        }
    }
}

/// Kotlin lexes these operators as one keyword; our parser keeps their punctuation separate.
fn compound_affix(source: &str, first: Token, second: Token) -> Option<Piece> {
    use TokenKind::*;
    if first.span.hi != second.span.lo {
        return None;
    }
    let combined = match (first.kind, second.kind) {
        (Not, KwIn) => true,
        (Not, Ident) => second.text(source) == "is",
        (Ident, Question) => first.text(source) == "as",
        _ => false,
    };
    combined.then_some(Piece {
        span: Span::new(first.span.lo, second.span.hi),
        starts_literal: false,
        ends_literal: false,
        affix: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_diagnostics_cover_template_boundaries_and_whole_operator_spans() {
        let source = r#"a `join`"${value}"join x
"str"!is Any
"str"as? Any
a join/*separator*/"str"
("str")
"#;
        let mut diags = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diags);
        assert!(diags.diags.is_empty());
        let errors = collect(source, &tokens, KotlinVersion::V2_5_0);
        let actual: Vec<_> = errors
            .iter()
            .map(|diag| {
                (
                    &source[diag.span.lo as usize..diag.span.hi as usize],
                    diag.name,
                    diag.message,
                )
            })
            .collect();
        let trailing = names::TRAILING_WHITESPACE_REQUIRED;
        let leading = names::LEADING_WHITESPACE_REQUIRED;
        assert_eq!(
            actual,
            [
                (
                    "`join`",
                    trailing,
                    "At least one trailing whitespace is required."
                ),
                (
                    "join",
                    leading,
                    "At least one leading whitespace is required."
                ),
                (
                    "!is",
                    leading,
                    "At least one leading whitespace is required."
                ),
                (
                    "as?",
                    leading,
                    "At least one leading whitespace is required."
                ),
            ]
        );
    }
}
