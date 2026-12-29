use crate::ast::{ExprId, StmtId};
use crate::diag::Span;
use crate::token::TokenKind;

impl crate::parser::Parser<'_> {
    /// `return`, `return expr`, `return@label`, `return@label expr`.
    ///
    /// Capture the label span before reducing it to a name in the return statement.
    pub(super) fn parse_return_statement(&mut self, start: crate::diag::Span) -> StmtId {
        self.bump();
        let (label, label_span) = self.parse_return_label();
        let value = if self.at_return_value_end() {
            None
        } else {
            Some(self.parse_expr())
        };
        let statement = self.finish_stmt(crate::ast::Stmt::Return(value, label), start);
        self.file
            .return_label_spans
            .record_statement(statement, label_span);
        statement
    }

    /// Whether the token after a `return` and its label closes the return without a value. This is
    /// kotlinc's `parseReturn`: a value only when it starts on the same line and the token can
    /// start an expression. A closing bracket, a comma, an `else`, a `when` entry's arrow or an
    /// operator that cannot begin an expression ends the return: in `if (c) return else alternative`
    /// the `else` belongs to the `if`, and the enclosing construct reports a token really out of place.
    fn at_return_value_end(&self) -> bool {
        self.at_eol_or_semicolon()
            || matches!(
                self.kind(),
                TokenKind::RBrace
                    | TokenKind::RParen
                    | TokenKind::RBracket
                    | TokenKind::Comma
                    | TokenKind::Colon
                    | TokenKind::Dot
                    | TokenKind::Eq
                    | TokenKind::Star
                    | TokenKind::Slash
                    | TokenKind::Percent
                    | TokenKind::EqEq
                    | TokenKind::NotEq
                    | TokenKind::RefEq
                    | TokenKind::RefNe
                    | TokenKind::Lt
                    | TokenKind::LtEq
                    | TokenKind::Gt
                    | TokenKind::GtEq
                    | TokenKind::Amp
                    | TokenKind::AndAnd
                    | TokenKind::OrOr
                    | TokenKind::Arrow
                    | TokenKind::DotDot
                    | TokenKind::DotDotLt
                    | TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::StarEq
                    | TokenKind::SlashEq
                    | TokenKind::PercentEq
                    | TokenKind::Question
                    | TokenKind::KwElse
                    | TokenKind::KwIn
                    | TokenKind::KwPackage
                    | TokenKind::KwClass
                    | TokenKind::KwVal
                    | TokenKind::KwVar
                    | TokenKind::TemplateEnd
                    | TokenKind::StrChunk
                    | TokenKind::Dollar
            )
    }

    /// The name and complete source span of the `@label` of a `return@label`.
    ///
    /// `return@` with no name following is accepted here and left unlabelled; the missing name is a
    /// parse-level concern reported elsewhere, and inventing a label would hide it.
    pub(super) fn parse_return_label(&mut self) -> (Option<String>, Option<Span>) {
        if !self.at_label_reference() {
            return (None, None);
        }
        let span = self.tok().span;
        self.bump();
        if !self.at(TokenKind::Ident) {
            return (None, Some(span));
        }
        let label = self.text().to_string();
        let label_span = Span::new(span.lo, self.tok().span.hi);
        self.bump();
        (Some(label), Some(label_span))
    }

    /// `return` in EXPRESSION position (`x ?: return@label null`).
    ///
    /// The value ends at the same tokens as in statement position, so a statement and an
    /// expression `return` close identically.
    pub(super) fn parse_return_expression(&mut self, start: Span) -> ExprId {
        self.bump();
        let (label, label_span) = self.parse_return_label();
        let value = if self.at_return_value_end() {
            None
        } else {
            Some(self.parse_expr())
        };
        let end = value
            .map(|value| self.file.expr_spans[value.0 as usize])
            .unwrap_or(start);
        let expression = self.file.add_expr(
            crate::ast::Expr::Return { value, label },
            Span::new(start.lo, end.hi),
        );
        self.file
            .return_label_spans
            .record_expression(expression, label_span);
        expression
    }
}
