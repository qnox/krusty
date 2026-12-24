//! Checked composable callback parameter shapes and the source uses they admit.

use crate::fx_hash::HashSet;
use crate::ir::{ExprId, FunId, IrExpr, IrFile};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{Ty, TypeName};

use super::composable_types::declared_composable_callback;
use super::unsupported;

/// A result callback already supplied by the caller uses its own compiled function type. Source
/// arguments need result-aware lambda creation and placement before they can cross this boundary.
pub(super) fn reject_result_callback_arguments(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    composable: TypeName,
    functions: &HashSet<FunId>,
    rejections: &mut Vec<PluginRejection>,
) {
    let result_callback_hosts = ir
        .package_functions
        .iter()
        .filter(|declaration| {
            functions.contains(&declaration.function) && declaration.ret != Ty::Unit
        })
        .filter(|declaration| {
            (0..declaration.params.len()).any(|index| {
                declared_composable_callback(ir, declaration.function, index, composable)
                    .is_some_and(|callback| callback.ret != Ty::Unit)
            })
        })
        .map(|declaration| declaration.function)
        .collect::<HashSet<_>>();
    if result_callback_hosts.is_empty() {
        return;
    }
    for (expression, node) in ir.exprs.iter().enumerate() {
        let IrExpr::Call { callee, .. } = node else {
            continue;
        };
        if callee
            .source_function()
            .is_some_and(|function| result_callback_hosts.contains(&function))
        {
            rejections.push(PluginRejection {
                refusal: true,
                span: source
                    .call_span(ir, expression as ExprId)
                    .unwrap_or(crate::diag::Span::new(0, 0)),
                message: unsupported("a source argument for a composable callback with a result"),
            });
        }
    }
}
