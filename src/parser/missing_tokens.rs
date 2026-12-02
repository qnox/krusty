//! Where a missing token is reported.
//!
//! kotlinc's `expect()` reports an expectation as an empty error element, which sits right after
//! the last token consumed (before any whitespace or comment), when nothing is left to skip: at
//! the end of the file, and at a brace, which its recovery never consumes. Otherwise the error
//! wraps the unexpected token.

use super::*;

impl Parser<'_> {
    /// Report that `what` was expected here.
    pub(super) fn report_missing_token(&mut self, what: &str) {
        let at = self.missing_token_span();
        self.diags
            .syntax_error(at, format!("Syntax error: Expecting {what}."));
    }

    /// A token that starts no member of the classifier body being parsed.
    pub(super) fn report_member_declaration_expected(&mut self) {
        let at = self.tok().span;
        self.diags
            .syntax_error(at, "Syntax error: Expecting member declaration.");
    }

    /// A token that starts no top-level declaration.
    pub(super) fn report_top_level_declaration_expected(&mut self) {
        let at = self.tok().span;
        self.diags
            .syntax_error(at, "Syntax error: Expecting a top level declaration.");
    }

    /// A parenthesized type list that is neither a function type nor a single parenthesized type.
    pub(super) fn report_function_type_arrow_expected(&mut self, span: Span) {
        self.diags
            .syntax_error(span, "expected '->' for function type");
    }

    /// The span a failed expectation is reported at.
    fn missing_token_span(&self) -> Span {
        match self.kind() {
            TokenKind::Eof | TokenKind::LBrace | TokenKind::RBrace => {
                self.i.checked_sub(1).map(|previous| {
                    let end = self.syntactic_ident_span(self.t[previous]).hi;
                    Span::new(end, end)
                })
            }
            _ => None,
        }
        .unwrap_or_else(|| self.tok().span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn parse_messages(source: &str) -> Vec<(String, u32, u32)> {
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let _ = parse(source, &tokens, &mut diagnostics);
        diagnostics
            .diags
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.msg.clone(),
                    diagnostic.span.lo,
                    diagnostic.span.hi,
                )
            })
            .collect()
    }

    #[test]
    fn a_missing_closing_brace_is_reported_right_after_the_last_token() {
        // kotlinc reports an empty error element after `{`, before the line break: 1:10.
        assert_eq!(
            parse_messages("fun a() {\n"),
            [("Syntax error: Expecting '}'.".to_string(), 9, 9)]
        );
        assert_eq!(
            parse_messages("fun a() {  // open\n\n"),
            [("Syntax error: Expecting '}'.".to_string(), 9, 9)]
        );
    }

    #[test]
    fn a_missing_closing_paren_before_a_brace_is_reported_after_the_last_token() {
        assert_eq!(
            parse_messages("fun f() { g(1 }"),
            [("Syntax error: Expecting ')'.".to_string(), 13, 13)]
        );
    }

    #[test]
    fn a_missing_brace_after_an_escaped_identifier_is_reported_after_its_closing_backtick() {
        // `x` occupies bytes 10..13 including both backticks; the empty error sits at 13.
        assert_eq!(
            parse_messages("fun f() { `x`"),
            [("Syntax error: Expecting '}'.".to_string(), 13, 13)]
        );
        assert_eq!(
            parse_messages("fun f() { g(`x` }"),
            [("Syntax error: Expecting ')'.".to_string(), 15, 15)]
        );
    }
}
