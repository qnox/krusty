//! Syntax common to type alias declarations in every scope.

use super::*;

impl Parser<'_> {
    /// Parse a type alias through its target. Each scope registers the declaration itself.
    pub(super) fn parse_type_alias_syntax(
        &mut self,
        visibility: Visibility,
    ) -> crate::ast::TypeAliasDecl {
        let annotations = self.take_pending_annotations();
        let annotation_args = self.take_pending_annotation_args();
        let start = self.tok().span;
        self.bump(); // `typealias`
        let name = self.ident_or_error("typealias name");
        let name_span = self.declaration_name_span;
        let (type_params, type_param_bound_spans) = if self.at(TokenKind::Lt) {
            let names = self.parse_type_params(start.lo).0;
            (names, std::mem::take(&mut self.type_parameter_bound_spans))
        } else {
            (Vec::new(), Vec::new())
        };
        self.expect(TokenKind::Eq, "'='");
        let target = self.parse_type();
        let end = self.t[self.i.saturating_sub(1)].span;
        let prefix = self.file.declaration_prefixes.at(start.lo);
        let declaration_start = prefix.map_or(start.lo, |prefix| prefix.declaration_start);
        let is_actual = prefix.is_some_and(|prefix| {
            prefix
                .modifiers
                .contains(crate::ast::ModifierKeyword::Actual)
        });
        crate::ast::TypeAliasDecl {
            name,
            annotations,
            annotation_args,
            type_params,
            type_param_bound_spans,
            target,
            span: Span::new(start.lo, end.hi),
            name_span,
            declaration_span: Span::new(declaration_start, end.hi),
            visibility,
            is_actual,
        }
    }
}
