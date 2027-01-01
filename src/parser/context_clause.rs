//! Parsing of a declaration's `context(…)` clause.
//!
//! A context clause precedes the declaration it belongs to and lowers to LEADING value parameters
//! (kotlinc's ABI), so the parser buffers it and the following function or property prepends it.
//! Keeping that here rather than in the parser facade also keeps the clause's own source span with
//! the code that reads it: a diagnostic about the clause is anchored on the `context` keyword, not
//! on whichever modifier happens to follow.

use super::{Param, Parser, TokenKind};

impl Parser<'_> {
    /// Whether the first entry in a `context(...)` clause has a top-level name/type separator.
    /// Looking only at the first token misclassifies a named parameter preceded by `noinline`,
    /// `crossinline`, `vararg`, or an annotation as a legacy unnamed context receiver.
    fn context_clause_has_named_parameters(&self, open: usize) -> bool {
        let mut parentheses = 0usize;
        let mut brackets = 0usize;
        let mut braces = 0usize;
        for token in self.t.iter().skip(open + 1) {
            match token.kind {
                TokenKind::LParen => parentheses += 1,
                TokenKind::RParen if parentheses != 0 => parentheses -= 1,
                TokenKind::RParen if brackets == 0 && braces == 0 => return false,
                TokenKind::LBracket => brackets += 1,
                TokenKind::RBracket => brackets = brackets.saturating_sub(1),
                TokenKind::LBrace => braces += 1,
                TokenKind::RBrace => braces = braces.saturating_sub(1),
                TokenKind::Colon if parentheses == 0 && brackets == 0 && braces == 0 => {
                    return true;
                }
                TokenKind::Comma if parentheses == 0 && brackets == 0 && braces == 0 => {
                    return false;
                }
                TokenKind::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// Buffer a `context(...)` clause for the following function or property.
    pub(super) fn maybe_parse_context_receivers(&mut self) -> Vec<String> {
        if !(self.at(TokenKind::Ident)
            && self.keyword_text("context")
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|t| t.kind == TokenKind::LParen))
        {
            return Vec::new();
        }
        let context_span = self.tok().span;
        self.pending_context_span = Some(context_span);
        self.note_declaration_prefix_token(context_span);
        self.bump(); // 'context'
        let named_parameters = self.context_clause_has_named_parameters(self.i);
        if named_parameters {
            if let Some(report) = self.syntax.unsupported_context_parameters.clone() {
                self.diags.report_error(context_span, report);
            }
            // A context parameter's own modifiers (`noinline`, `crossinline`) belong to that
            // parameter, not to the declaration whose modifier list this clause sits in.
            let declaration_prefix = std::mem::take(&mut self.declaration_prefix);
            self.pending_context_params = self.parse_param_list();
            self.declaration_prefix = declaration_prefix;
            for parameter in &mut self.pending_context_params {
                parameter.context_kind = if parameter.name == "_" {
                    crate::types::ContextParameterKind::Anonymous
                } else {
                    crate::types::ContextParameterKind::Named
                };
            }
        } else {
            if !self.syntax.context_receivers {
                self.diags.error(
                    context_span,
                    "the feature 'context receivers' is disabled".to_string(),
                );
            }
            self.pending_context_params = self.parse_context_receiver_list();
        }
        self.skip_semicolons();
        // Modifiers/annotations may follow the context prefix (`context(a: A) private fun …`);
        // consume them so the declaration keyword is next, and RETURN them so the caller keeps the
        // visibility/modality (annotations buffer as pending, read by the declaration parser).
        if self.at(TokenKind::At) || self.at_modifier() {
            let m = self.extend_decl_prefix();
            self.skip_semicolons();
            m
        } else {
            Vec::new()
        }
    }

    /// The buffered context clause of a class-like declaration. Neither supported kotlinc binds a
    /// context clause on a class at any language version, so the classifier keeps no parameters and
    /// its body checks as if the clause were never written, as in kotlinc. Once `ContextParameters`
    /// is on kotlinc also reports the clause itself, so its spans survive for the checker to report.
    pub(super) fn take_class_context_params(
        &mut self,
    ) -> (Vec<Param>, Option<crate::ast::RejectedContextClause>) {
        let clause = self.pending_context_span.take();
        let params = std::mem::take(&mut self.pending_context_params);
        let Some(span) = clause.filter(|_| !params.is_empty()) else {
            return (params, None);
        };
        if !self.syntax.context_parameters {
            return (Vec::new(), None);
        }
        let unnamed = params
            .iter()
            .filter(|parameter| {
                parameter.context_kind == crate::types::ContextParameterKind::LegacyReceiver
            })
            .map(|parameter| parameter.span)
            .collect();
        (
            Vec::new(),
            Some(crate::ast::RejectedContextClause { span, unnamed }),
        )
    }

    /// Parse legacy `context(A, B)` receivers into unnamed leading semantic parameters. Their
    /// declaration context count retains receiver behavior; `_` prevents a value binding for a
    /// receiver that has no source parameter name.
    fn parse_context_receiver_list(&mut self) -> Vec<Param> {
        let mut receivers = Vec::new();
        self.expect(TokenKind::LParen, "'('");
        self.skip_semicolons();
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            let ty = self.parse_declared_type();
            receivers.push(Param {
                name: "_".to_owned(),
                name_span: None,
                span: ty.span,
                ty,
                context_kind: crate::types::ContextParameterKind::LegacyReceiver,
                is_vararg: false,
                vararg_span: None,
                is_materialized_lambda: false,
                is_crossinline: false,
                default: None,
                annotations: Vec::new(),
                annotation_args: Vec::new(),
            });
            self.skip_semicolons();
            if !self.eat(TokenKind::Comma) {
                break;
            }
            self.skip_semicolons();
        }
        self.expect(TokenKind::RParen, "')'");
        receivers
    }
}
