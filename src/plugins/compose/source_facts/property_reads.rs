//! A read of a dependency property whose getter is composable is a call of that getter: kotlinc's
//! plugin gives the getter the caller's composer and `$changed` as it does any composable function.
//! The read becomes the ordinary call of the getter before the pass collects composable calls, so
//! one path gives every composable call its composer parameters.
use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrFile};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::TypeName;

/// Replace every read of a dependency property with a composable getter by a call of the getter.
/// The call is the one the backend makes of the accessor, so a member, an extension and a member
/// extension property each pass their receiver in its own slot, and a read through `super`, which
/// is no ordinary call, is refused.
pub(super) fn call_composable_getters(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    composable: TypeName,
    rejections: &mut Vec<PluginRejection>,
) {
    for index in 0..ir.exprs.len() {
        let IrExpr::Checked(operation) = &ir.exprs[index] else {
            continue;
        };
        let operation: &IrCheckedOperation = operation;
        let IrCheckedOperation::ExternalPropertyRead {
            arguments,
            result,
            source_receiver,
            ..
        } = operation
        else {
            continue;
        };
        let Some(read) = source.checked.dependency_property_getter(operation) else {
            continue;
        };
        if !source
            .checked
            .dependency_annotations(read.getter)
            .contains(&composable)
        {
            continue;
        }
        let expression = index as ExprId;
        let callee = match read.callee {
            Ok(callee) => callee,
            Err(reason) => {
                rejections.push(PluginRejection {
                    refusal: true,
                    span: source
                        .expression_span(ir, expression)
                        .unwrap_or(crate::diag::Span::new(0, 0)),
                    message: super::unsupported(&format!(
                        "a read of a composable property: {reason}"
                    )),
                });
                continue;
            }
        };
        let (result, source_receiver) = (*result, *source_receiver);
        let call = IrExpr::Call {
            callee: Box::new(callee),
            dispatch_receiver: read.receiver,
            args: arguments.clone(),
        };
        ir.exprs[index] = call;
        ir.set_logical_type(expression, result);
        if let Some(receiver) = source_receiver {
            ir.ext_call_source_receiver.insert(expression, receiver);
        }
    }
}
