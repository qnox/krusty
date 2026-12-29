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
            vararg_index,
            set,
        } = parameters;
        let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg_index, arg_tys.len(), set)
        else {
            return false;
        };
        for (source, parameter) in parameters.into_iter().enumerate() {
            let declared = params[parameter];
            let expected = if vararg_index == Some(parameter) {
                declared.array_read_elem().unwrap_or(declared)
            } else {
                declared
            };
            // A parameter the platform passes erased asserts no argument.
            self.expect_call_arg_labeled(
                scope,
                ParameterTypeExpectation {
                    enhanced: erased.get(parameter).copied().unwrap_or(false),
                    ..ParameterTypeExpectation::new(expected, expected)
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
