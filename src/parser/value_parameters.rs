//! Value-parameter lists.
//!
//! One parameter list is parsed the same way wherever it is written — a function, a secondary
//! constructor, an accessor — so the modifiers a parameter may carry are read in exactly one
//! place.

use super::*;

impl Parser<'_> {
    /// Parse `(a: A, vararg b: B, noinline c: () -> Unit = …)`, positioned on the `(`.
    pub(super) fn parse_param_list(&mut self) -> Vec<Param> {
        let mut params = Vec::new();
        let open = self.tok().span;
        if !self.expect(TokenKind::LParen, "'('") {
            // `fun` with no parameter list still owes a `)`, reported on the token that is there.
            self.expect(TokenKind::RParen, "')'");
            return params;
        }
        self.skip_semicolons();
        let mut closed_by_enclosing = false;
        let mut expecting_parameter = true;
        while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
            // `}` belongs to the enclosing class. Parsing it as a parameter cascades
            // "expected parameter name / ':' / type / ')'" at the brace. kotlinc reports one
            // syntax error at the unclosed `(`.
            if self.at(TokenKind::RBrace) {
                closed_by_enclosing = true;
                break;
            }
            expecting_parameter = false;
            let prefix_start = self.i;
            let mut pmods = Vec::new();
            let mut pannos = Vec::new();
            let mut pannos_args = Vec::new();
            // `value` is a valid parameter name in Kotlin; only collect real parameter modifiers. A modifier
            // soft keyword used as a NAME (`fun f(open: Int)`) is left for the name parse below —
            // `skip_decl_prefix` stops before a modifier-ident that is immediately followed by `:`.
            if self.at(TokenKind::At) || (self.at_modifier() && self.text() != "value") {
                pmods = self.skip_decl_prefix(); // `@Anno`, `vararg`, `noinline`, … on a parameter
                pannos = self.take_pending_annotations();
                pannos_args = self.take_pending_annotation_args();
            }
            let is_vararg = pmods.iter().any(|m| m == "vararg");
            let vararg_span = is_vararg.then(|| {
                self.t[prefix_start..self.i]
                    .iter()
                    .find(|token| self.token_keyword_text(**token, "vararg"))
                    .map(|token| token.span)
                    .expect("a vararg parameter must retain its source modifier")
            });
            // `noinline` is the declaration's own statement that this argument is a real closure
            // rather than a body spliced at each use. Nothing downstream can recover it from the
            // parameter's TYPE: a `noinline` parameter is function-typed exactly like the spliced
            // one beside it.
            //
            // `crossinline` is NOT this. It forbids a non-local return from the lambda, and the
            // reference compiler still inlines the body, so such a parameter owns no local either.
            let is_materialized_lambda = pmods.iter().any(|modifier| modifier == "noinline");
            let is_crossinline = pmods.iter().any(|modifier| modifier == "crossinline");
            let (pname, name_span) = if self.at(TokenKind::Ident) {
                let name = (self.text().to_string(), Some(self.tok().span));
                if name.0.bytes().all(|byte| byte == b'_') && !self.escaped_ident() {
                    self.file
                        .unescaped_underscore_names
                        .record_declaration(self.tok().span.lo);
                }
                self.bump();
                name
            } else {
                self.diags
                    .syntax_error(self.tok().span, "expected parameter name");
                ("<error>".to_string(), None)
            };
            self.expect(TokenKind::Colon, "':'");
            let ty = self.parse_vararg_aware_type(is_vararg);
            let default_operator = self.eat_span(TokenKind::Eq);
            let default = if default_operator.is_some() {
                self.skip_semicolons();
                Some(self.parse_expr())
            } else {
                None
            };
            if let (Some(operator), Some(default)) = (default_operator, default) {
                self.file.value_operator_spans.insert(default.0, operator);
            }
            let span = Span::new(
                self.t[prefix_start].span.lo,
                self.t[self.i.saturating_sub(1)].span.hi,
            );
            params.push(Param {
                name: pname,
                name_span,
                ty,
                span,
                context_kind: crate::types::ContextParameterKind::None,
                is_vararg,
                vararg_span,
                is_materialized_lambda,
                is_crossinline,
                default,
                annotations: pannos,
                annotation_args: pannos_args,
            });
            self.skip_semicolons();
            if !self.eat(TokenKind::Comma) {
                break;
            }
            self.skip_semicolons();
            expecting_parameter = true;
        }
        if closed_by_enclosing {
            self.diags
                .syntax_error(Span::new(open.hi, open.hi), "Syntax error: Expecting ')'.");
        } else if expecting_parameter && self.at(TokenKind::Eof) {
            // The list ended while a parameter was still required. kotlinc reports these three
            // syntax errors at the EOF token, not a parameter-name / ':' / type cascade.
            let at = self.tok().span;
            self.diags
                .syntax_error(at, "Syntax error: Parameter name expected.");
            self.diags
                .syntax_error(at, "Syntax error: Expecting comma or ')'.");
            self.diags.syntax_error(at, "Syntax error: Expecting ')'.");
        } else {
            self.expect(TokenKind::RParen, "')'");
        }
        params
    }

    /// A parameter's written type. On a `vararg` parameter it is the element type, flagged so the
    /// checker can see that the parameter's own type is the array of it.
    pub(super) fn parse_vararg_aware_type(&mut self, is_vararg: bool) -> TypeRef {
        let mut ty = self.parse_type();
        // A `vararg` parameter's own type is the array, so the written element type is not the
        // declared one.
        self.note_declared_type(&ty, !is_vararg);
        ty.flags = ty.flags.with_vararg_element(is_vararg);
        ty
    }
}
