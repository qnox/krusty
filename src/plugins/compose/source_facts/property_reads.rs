//! A read of a dependency property whose getter is composable is a call of that getter: kotlinc's
//! plugin gives the getter the caller's composer and `$changed` as it does any composable function.
//! The read becomes the ordinary call of the getter before the pass collects composable calls, so
//! one path gives every composable call its composer parameters.
use crate::ir::{Callee, IrCheckedOperation, IrExpr, IrFile};
use crate::plugins::PluginSourceView;
use crate::types::TypeName;

/// Replace every read of a dependency property with a composable getter by a call of the getter.
pub(super) fn call_composable_getters(
    ir: &mut IrFile,
    source: &PluginSourceView<'_>,
    composable: TypeName,
) {
    for index in 0..ir.exprs.len() {
        let IrExpr::Checked(operation) = &ir.exprs[index] else {
            continue;
        };
        let IrCheckedOperation::ExternalPropertyRead {
            target,
            receiver,
            arguments,
            parameters,
            result,
            substitutions,
            source_receiver,
            ..
        } = &**operation
        else {
            continue;
        };
        let Some(getter) = source.checked.dependency_property_getter(*target) else {
            continue;
        };
        if !source
            .checked
            .dependency_annotations(getter)
            .contains(&composable)
        {
            continue;
        }
        let call = IrExpr::Call {
            callee: Box::new(Callee::External {
                target: getter,
                default_provider: None,
                params: parameters.clone(),
                ret: *result,
                substitutions: substitutions.clone(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: *receiver,
            args: arguments.clone(),
        };
        let (result, source_receiver) = (*result, *source_receiver);
        ir.exprs[index] = call;
        let expression = index as crate::ir::ExprId;
        ir.set_logical_type(expression, result);
        if let Some(receiver) = source_receiver {
            ir.ext_call_source_receiver.insert(expression, receiver);
        }
    }
}
