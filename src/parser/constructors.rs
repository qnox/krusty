//! Secondary-constructor declarations.
//!
//! A class body and an enum body reach the same `constructor(…)` syntax by different routes, and
//! each used to parse it separately — two copies that had already drifted in spelling and would
//! drift in behaviour the moment one of them learned something new.

use super::*;

impl Parser<'_> {
    /// Parse one `constructor(params) [: this(args) | : super(args)] [{ body }]`, positioned on the
    /// `constructor` keyword. Pending annotations belong to it and are taken here.
    pub(super) fn parse_secondary_constructor(&mut self, modifiers: &[String]) -> SecondaryCtor {
        let annotations = self.take_pending_annotations();
        let annotation_args = self.take_pending_annotation_args();
        let keyword = self.tok().span;
        // The modifier tokens were consumed before this parser ran, so the declaration's own start
        // is the earliest one of them; a constructor with no modifiers starts at its keyword.
        let start = modifiers
            .iter()
            .filter_map(|modifier| declaration_modifiers::span(self, modifiers, modifier))
            .map(|span| span.lo)
            .min()
            .unwrap_or(keyword.lo);
        self.bump(); // 'constructor'
        let params = self.parse_param_list();
        let signature_end = self.t[self.i.saturating_sub(1)].span.hi;
        let mut delegation = CtorDelegation::None;
        // kotlinc builds an implicit delegation at the `)` that closes the parameter list.
        let mut delegation_offset = signature_end.saturating_sub(1);
        let mut delegation_keyword = Span::new(0, 0);
        let mut delegation_argument_name_spans = Vec::new();
        if self.eat(TokenKind::Colon) {
            self.skip_semicolons();
            let target = if self.at(TokenKind::Ident) {
                let target = self.text().to_string();
                delegation_keyword = self.tok().span;
                delegation_offset = delegation_keyword.lo;
                self.bump();
                target
            } else {
                String::new()
            };
            let (args, names, name_spans) = self.parse_delegation_arguments();
            if names.iter().any(|name| name.is_some()) {
                delegation_argument_name_spans = name_spans;
            }
            let call = CtorDelegationCall {
                args,
                names,
                trailing_lambda: false,
            };
            delegation = match target.as_str() {
                "this" => CtorDelegation::This(call),
                "super" => CtorDelegation::Super(call),
                _ => {
                    self.diags.syntax_error(
                        keyword,
                        "expected 'this' or 'super' in constructor delegation",
                    );
                    CtorDelegation::None
                }
            };
        }
        // A bodyless constructor ends at its delegation, not at the newlines skipped after it.
        let mut end = self.t[self.i.saturating_sub(1)].span.hi;
        self.skip_semicolons();
        let body = self
            .at(TokenKind::LBrace)
            .then(|| self.parse_block_expr(false));
        if body.is_some() {
            end = self.t[self.i.saturating_sub(1)].span.hi;
        }
        SecondaryCtor {
            annotations,
            annotation_args,
            params,
            delegation,
            body,
            span: Span::new(keyword.lo, end),
            is_actual: modifiers.iter().any(|modifier| modifier == "actual"),
            declaration_span: Span::new(start, end),
            signature_span: Span::new(keyword.lo, signature_end),
            // The debug-line post-pass rewrites these to their lines, the way it rewrites every
            // other declaration's; the delegation carries its OFFSET until then.
            decl_line: 0,
            delegation_line: delegation_offset,
            delegation_keyword,
            delegation_argument_name_spans,
            decl_end_line: 0,
            visibility: visibility_of(modifiers),
            visibility_written: has_visibility_modifier(modifiers),
        }
    }

    /// A constructor delegation's parenthesized arguments, with each argument's name and the span
    /// of its `name =` label.
    fn parse_delegation_arguments(
        &mut self,
    ) -> (Vec<ExprId>, Vec<Option<String>>, Vec<Option<Span>>) {
        if !self.eat(TokenKind::LParen) {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let arguments = self.parse_call_argument_list();
        self.expect(TokenKind::RParen, "')'");
        arguments
    }
}
