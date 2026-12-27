//! Where one statement of a block ends and the next may begin.
//!
//! kotlinc's `parseStatements` accepts a statement boundary only at `;`, at a line break, or at the
//! block's closing brace. Another token on the same line is an error. A hard keyword that starts a
//! statement gets an empty error right after the preceding token or comment (before whitespace),
//! matching kotlinc's `PsiBuilder` empty error element, and is then parsed as the next statement;
//! any other token is wrapped, with the tokens after it up to the end of the line, in the error.

use super::*;

/// Hard keywords written as identifiers that can start a statement.
const IDENTIFIER_STATEMENT_KEYWORDS: [&str; 9] = [
    "this",
    "super",
    "throw",
    "break",
    "continue",
    "object",
    "interface",
    "typealias",
    "try",
];

impl Parser<'_> {
    /// Check the boundary after a statement of a block or a lambda body.
    pub(super) fn require_statement_separator(&mut self) {
        if matches!(
            self.kind(),
            TokenKind::Semicolon | TokenKind::RBrace | TokenKind::Eof
        ) || self.newline_before()
        {
            return;
        }
        const MESSAGE: &str =
            "Syntax error: Unexpected tokens (use ';' to separate expressions on the same line).";
        if self.at_hard_statement_keyword() {
            let at = self.empty_separator_error_span();
            self.diags.syntax_error(at, MESSAGE);
            return;
        }
        // The error wraps the tokens up to the end of the line; at a brace, which it never takes,
        // it is empty and sits right after the last token consumed.
        let first = self.tok().span;
        let mut end = None;
        while !matches!(
            self.kind(),
            TokenKind::Semicolon | TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof
        ) && (end.is_none() || !self.newline_before())
        {
            end = Some(self.tok().span.hi);
            self.bump();
        }
        let span = match end {
            Some(end) => Span::new(first.lo, end),
            None => self.empty_separator_error_span(),
        };
        self.diags.syntax_error(span, MESSAGE);
    }

    /// Where kotlinc places an empty `SYNTAX` error at the current boundary: right after the
    /// previous non-whitespace character (token or comment) before the current token.
    fn empty_separator_error_span(&self) -> Span {
        let Some(previous) = self.i.checked_sub(1) else {
            return self.tok().span;
        };
        let prev_end = self.t[previous].span.hi as usize;
        let next_start = self.tok().span.lo as usize;
        let after = if prev_end <= next_start && next_start <= self.src.len() {
            prev_end + self.src[prev_end..next_start].trim_end().len()
        } else {
            prev_end
        };
        let after = after as u32;
        Span::new(after, after)
    }

    /// kotlinc's `STATEMENT_NEW_LINE_QUICK_RECOVERY_SET`: a keyword that starts a statement.
    fn at_hard_statement_keyword(&self) -> bool {
        matches!(
            self.kind(),
            TokenKind::KwFun
                | TokenKind::KwClass
                | TokenKind::KwVal
                | TokenKind::KwVar
                | TokenKind::KwReturn
                | TokenKind::KwIf
                | TokenKind::KwWhen
                | TokenKind::KwWhile
                | TokenKind::KwDo
                | TokenKind::KwFor
                | TokenKind::KwTrue
                | TokenKind::KwFalse
                | TokenKind::KwNull
        ) || (self.kind() == TokenKind::Ident
            && self.keyword_text_any(&IDENTIFIER_STATEMENT_KEYWORDS))
    }

    /// True when the current token is an explicit `;`. Used to detect an empty loop body
    /// (`while (c);`), which must not swallow the following statement as the body.
    fn at_semicolon(&self) -> bool {
        self.at(TokenKind::Semicolon)
    }

    /// Parse a loop body after the header's closing `)`. An explicit `;` is an empty body
    /// (`while (c);`, `for (…);`) — left for [`Self::require_statement_separator`] so the
    /// following statement is not mistaken for the body.
    pub(super) fn parse_loop_body(&mut self) -> ExprId {
        if self.at_semicolon() {
            // The `;` stays for the statement boundary after the loop, as in kotlinc.
            let sp = self.tok().span;
            self.file.add_expr(
                Expr::Block {
                    stmts: Vec::new(),
                    trailing: None,
                },
                sp,
            )
        } else {
            self.skip_semicolons();
            self.parse_branch(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    const MESSAGE: &str =
        "Syntax error: Unexpected tokens (use ';' to separate expressions on the same line).";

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
    fn a_statement_keyword_on_the_same_line_is_reported_where_it_stands() {
        assert_eq!(
            parse_messages("fun f() { val a = 1 val b = 2 }"),
            [(MESSAGE.to_string(), 19, 19)]
        );
        assert_eq!(
            parse_messages("fun f() { val a = 1 /*c*/ val b = 2 }"),
            [(MESSAGE.to_string(), 25, 25)]
        );
    }

    #[test]
    fn other_tokens_on_the_same_line_are_wrapped_up_to_the_line_break() {
        assert_eq!(
            parse_messages("fun f() {\n    val a = 1 1 2\n}"),
            [(MESSAGE.to_string(), 24, 27)]
        );
    }

    #[test]
    fn an_expression_body_takes_the_semicolon_that_ends_it() {
        assert_eq!(
            parse_messages("fun f(x: Int) { fun g() = x; g() }"),
            [(MESSAGE.to_string(), 29, 32)]
        );
        assert_eq!(parse_messages("fun f(x: Int) { fun g() = x;\n g() }"), []);
    }

    #[test]
    fn an_empty_loop_body_leaves_its_semicolon_as_the_boundary() {
        assert_eq!(parse_messages("fun f() { while (false); return }"), []);
        assert_eq!(
            parse_messages("fun f(l: List<Int>) { for (i in l); return }"),
            []
        );
    }

    #[test]
    fn a_semicolon_or_a_closing_brace_ends_a_statement() {
        assert_eq!(parse_messages("fun f() { val a = 1; val b = 2 }"), []);
        assert_eq!(parse_messages("fun f() = run { val a = 1; a }"), []);
    }
}
