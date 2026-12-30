//! The expected types of an indexed operator's arguments: `a[i]` and `a[i] = v` map their operands
//! onto the selected operator's parameters, a parameter the platform passes erased asserting nothing.

use super::selected_argument_commitment::indexed_operator_argument_parameters;
use super::{Checker, CheckerScope, ParameterTypeExpectation};
use crate::ast::ExprId;
use crate::libraries::ParamFlags;
use crate::types::Ty;

/// The selected operator's parameters and how the call's operands map onto them.
pub(super) struct IndexedOperatorParameters<'a> {
    pub(super) params: &'a [Ty],
    /// The parameters as declared, before the call's type variables were bound, when the selected
    /// declaration is generic. A platform argument is asserted only where the declared type
    /// excludes null, so `set(key: K, ...)` over `Map<String, V>` asserts no key.
    pub(super) declared: Option<&'a [Ty]>,
    pub(super) vararg_index: Option<usize>,
    /// Whether the call is the assignment form `a[i] = v`.
    pub(super) set: bool,
}

impl Checker<'_> {
    pub(super) fn expect_indexed_operator_params(
        &mut self,
        scope: &CheckerScope<'_>,
        parameters: IndexedOperatorParameters<'_>,
        args: &[ExprId],
        arg_tys: &[Ty],
        erased: ParamFlags,
    ) -> bool {
        let IndexedOperatorParameters {
            params,
            declared: declared_params,
            vararg_index,
            set,
        } = parameters;
        let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg_index, arg_tys.len(), set)
        else {
            return false;
        };
        for (source, parameter) in parameters.into_iter().enumerate() {
            let element = |ty: Ty| {
                if vararg_index == Some(parameter) {
                    ty.array_read_elem().unwrap_or(ty)
                } else {
                    ty
                }
            };
            let expected = element(params[parameter]);
            let declared = declared_params
                .and_then(|declared| declared.get(parameter))
                .map_or(expected, |&declared| element(declared));
            // A parameter the platform passes erased asserts no argument.
            self.expect_call_arg_labeled(
                scope,
                ParameterTypeExpectation {
                    enhanced: erased.get(parameter).copied().unwrap_or(false),
                    ..ParameterTypeExpectation::new(expected, declared)
                },
                args[source],
                arg_tys[source],
                false,
                None,
            );
        }
        true
    }
}
