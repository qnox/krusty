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

    /// Report what an `infix` modifier requires of its function.
    pub(super) fn check_infix_declaration(&mut self, function: &FunDecl, member: bool) {
        for diagnostic in
            crate::declaration_validation::infix_declaration_diagnostics(function, member)
        {
            self.diags
                .error(diagnostic.span, diagnostic.message.to_string());
        }
    }
}
