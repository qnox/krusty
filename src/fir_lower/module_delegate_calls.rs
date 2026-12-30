//! A delegate convention member declared in another source file of the module.

use crate::fir::{DeclarationFlags, DeclarationId, FirDelegateCall, ResolvedModuleIndex};
use crate::ir::{Callee, ExprId, IrExpr, IrFile};

use super::delegated_properties::materialize_delegated_receiver;
use super::FirFileLoweringFailure;

/// The instance a convention member is called on, and the value it applies to: the same one for a
/// member, the delegate as an extension receiver for a member extension.
pub(super) struct MemberReceivers {
    pub(super) dispatch: ExprId,
    pub(super) value: ExprId,
}

/// A convention member whose declaring class is in another source file of the module.
pub(super) struct ModuleMember<'a> {
    pub(super) call: &'a FirDelegateCall,
    pub(super) target: crate::fir::CallableId,
    pub(super) owner: &'a crate::fir::ResolvedClassifierHeader,
    pub(super) receiver: MemberReceivers,
    pub(super) arguments: Vec<ExprId>,
}

/// The call a backend realizes from the module declaration itself. A member extension takes the
/// extension receiver among its parameters, after the context parameters.
pub(super) fn module_member_call(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    property: DeclarationId,
    member: ModuleMember<'_>,
) -> Result<ExprId, FirFileLoweringFailure> {
    let ModuleMember {
        call,
        target,
        owner,
        receiver,
        mut arguments,
    } = member;
    let callable = index
        .callable(target)
        .ok_or(FirFileLoweringFailure::MissingCallable(property))?;
    let missing = || FirFileLoweringFailure::MissingCallable(callable.declaration);
    let signature = index.signature(callable.declaration).ok_or_else(missing)?;
    let mut parameters = signature
        .parameters
        .iter()
        .map(|ty| ty.get())
        .collect::<Vec<_>>();
    // `call.extension` with a separate dispatch receiver: the delegate's value is an argument.
    if call.extension {
        let position = callable.shape.context_parameter_count as usize;
        let extension_receiver = callable.shape.extension_receiver.ok_or_else(missing)?;
        let value = materialize_delegated_receiver(
            ir,
            receiver.value,
            call.receiver.get(),
            call.declared_receiver
                .map_or_else(|| extension_receiver.get(), |declared| declared.get()),
        );
        arguments.insert(position, value);
        parameters.insert(position, extension_receiver.get());
    }
    let declared_parameters = parameters.clone().into_boxed_slice();
    let expression = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Virtual {
            owner: owner.classifier,
            name: index.callable_name(target).ok_or_else(missing)?.to_owned(),
            descriptor: String::new(),
            params: Some((parameters, signature.result.get())),
            interface: index
                .declaration_header(owner.declaration)
                .is_some_and(|header| header.flags.has(DeclarationFlags::INTERFACE)),
            module_target: Some(target),
            target: Some(crate::ir::IrVirtualTarget::Function(
                crate::fir::ResolvedFunctionOverrideTarget::Module(target),
            )),
        }),
        dispatch_receiver: Some(receiver.dispatch),
        args: arguments,
    });
    ir.call_declared_params
        .insert(expression, declared_parameters);
    Ok(expression)
}
