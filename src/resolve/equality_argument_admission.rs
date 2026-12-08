//! Whether an argument still fits its parameter once an expected-result equality has fixed a
//! formal. Ordinary calls and constructors commit that equality through one operation, so they
//! also admit its arguments through one predicate.

use crate::ast::ExprId;
use crate::types::Ty;

use super::integer_constants::call_arg_kind;
use super::{Checker, CheckerScope};

impl Checker<'_> {
    /// `argument`, written with the type `nominal`, against `parameter` after the equality has been
    /// substituted into it. The argument fits when its contextual type is assignable, when an
    /// integer literal adapts to the parameter, or when it is a call whose own result can still
    /// bind to the parameter.
    pub(super) fn argument_fits_equality_substitution(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        parameter: Ty,
    ) -> bool {
        let contextual = self.argument_type_for_expected(scope, argument, nominal, parameter);
        self.receiver_is_assignable(contextual, parameter)
            || call_arg_kind(self.file, argument, nominal).adapts_integer_literal_to(parameter)
            || self.call_result_can_bind_expected(argument, parameter)
    }
}
