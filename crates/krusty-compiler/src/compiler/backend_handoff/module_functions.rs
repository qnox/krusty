//! Which module function a call in one checked file selected, and the calls of module functions a
//! plugin writes into it, by the module's finished declaration index.

use crate::fir::{CallableId, DeclarationFlags, DeclarationId, ResolvedModuleIndex};
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile, IrVirtualTarget};
use crate::plugins::module_functions::ModuleCallee;

pub(super) fn callee<'a>(
    index: &'a ResolvedModuleIndex,
    ir: &IrFile,
    expression: ExprId,
) -> Option<ModuleCallee<'a>> {
    let (target, dispatched) = match &ir.exprs[expression as usize] {
        IrExpr::Call {
            callee,
            dispatch_receiver,
            ..
        } => {
            let target = match &**callee {
                Callee::Local { function, .. }
                | Callee::LocalDefault(function)
                | Callee::LocalWithDefaults { function, .. }
                | Callee::ClassStatic { function, .. }
                | Callee::ClassStaticWithDefaults { function, .. } => declared(ir, *function)?,
                Callee::Module { target, .. } | Callee::ModuleWithDefaults { target, .. } => {
                    *target
                }
                Callee::Virtual {
                    module_target: Some(target),
                    target: Some(IrVirtualTarget::Function(_)),
                    ..
                } => *target,
                _ => return None,
            };
            (target, dispatch_receiver.is_some())
        }
        IrExpr::MethodCall { class, index, .. } => {
            let function = *ir.classes[*class as usize].methods.get(*index as usize)?;
            (declared(ir, function)?, true)
        }
        _ => return None,
    };
    let header = index.callable(target)?;
    let owner = match index.enclosing_classifier(header.declaration) {
        Some(classifier) => classifier.classifier,
        None => {
            let anchor = index.declaration_anchor(header.declaration)?;
            index.source_package(anchor.source)?
        }
    };
    Some(ModuleCallee {
        owner,
        name: index.callable_name(target)?,
        receiver: dispatched || header.shape.extension_receiver.is_some(),
        inline: index
            .declaration_header(header.declaration)?
            .flags
            .has(DeclarationFlags::INLINE),
    })
}

/// The declaration `function` of this file was lowered from.
fn declared(ir: &IrFile, function: FunId) -> Option<CallableId> {
    ir.checked_callable_functions
        .iter()
        .find_map(|(&callable, &candidate)| (candidate == function).then_some(callable))
}

/// The callee of a call, written in this file, of the module function `declaration`: its own
/// function when the file declares it, and otherwise the module's.
pub(super) fn call(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    declaration: DeclarationId,
) -> Option<Callee> {
    let target = index.callable_for_declaration(declaration)?.id;
    if let Some(&function) = ir.checked_callable_functions.get(&target) {
        return Some(Callee::Local {
            function,
            type_arguments: Box::default(),
        });
    }
    crate::fir_lower::publish_callable(index, ir, target).ok()?;
    let record = ir.referenced_module_callables.get(&target)?;
    Some(Callee::Module {
        target,
        name: record.name.to_string(),
        params: record.parameters.to_vec(),
        ret: record.result,
    })
}
