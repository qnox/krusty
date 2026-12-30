//! Checks of a declaration's written shape, independent of its body.

use super::*;

impl Checker<'_> {
    /// Record a parameter list, whose declarations conflict with each other by name.
    pub(super) fn check_duplicate_param_names(
        &mut self,
        scope: &CheckerScope<'_>,
        params: &[Param],
        anonymous_prefix: usize,
    ) {
        let list = scope::ScopeFrame::next();
        for (index, parameter) in params.iter().enumerate() {
            if index < anonymous_prefix && parameter.name == "_" {
                continue;
            }
            let ty = self.type_ref_ty_silent(scope, &parameter.ty);
            self.record_value_parameter_declaration(list, parameter, ty);
        }
    }

    /// The flow-narrowed type of a stable property READ (`a.b`, `a?.b`, `this.b`): when an
    /// enclosing condition proved this exact access path non-null or `is T`, the read sees the
    /// narrowed type, and the lowerer emits the `checkcast`/unbox from its generic per-expression
    /// coercion (`info.ty(e)` against the property's physical type). Re-validated against the
    /// CURRENT scope state — a changed binding or an unstable step drops the narrowing.
    pub(super) fn check_infix_declaration(&mut self, function: &FunDecl, member: bool) {
        for diagnostic in
            crate::declaration_validation::infix_declaration_diagnostics(function, member)
        {
            self.diags
                .error(diagnostic.span, diagnostic.message.to_string());
        }
    }
}
