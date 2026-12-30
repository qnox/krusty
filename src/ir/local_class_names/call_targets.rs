//! Renaming the classifiers that the target of a call, a property access or a callable reference
//! names.

use super::*;

fn property_target(target: &mut crate::fir::FirPropertyTarget, names: &IdentityRemap<'_>) {
    match target {
        crate::fir::FirPropertyTarget::Module { inline_splice, .. } => {
            inline_accessor_splice(inline_splice, names);
        }
        crate::fir::FirPropertyTarget::External {
            receiver,
            parameters,
            result,
            dispatch,
            ..
        } => {
            if let Some(receiver) = receiver {
                resolved_ty(receiver, names);
            }
            for parameter in parameters {
                resolved_ty(parameter, names);
            }
            resolved_ty(result, names);
            if let crate::fir::FirPropertyDispatch::Super {
                qualifier,
                owner,
                dispatch_owner,
                ..
            } = dispatch
            {
                name(qualifier, names);
                name(owner, names);
                name(dispatch_owner, names);
            }
        }
    }
}

pub(super) fn forwarder_results(
    results: &mut crate::ir::IrForwarderResults,
    names: &IdentityRemap<'_>,
) {
    results.declared = ty(results.declared, names);
    tys(&mut results.overridden, names);
}

pub(super) fn property_reference_target(
    target: &mut crate::fir::FirPropertyReferenceTarget,
    names: &IdentityRemap<'_>,
) {
    match target {
        crate::fir::FirPropertyReferenceTarget::Module(_) => {}
        crate::fir::FirPropertyReferenceTarget::SpecializedModule {
            reflection_owner,
            receiver,
            property_type,
            declared_receiver,
            declared_property_type,
            getter_inline_splice,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                name(owner, names);
            }
            if let Some(receiver) = receiver {
                resolved_ty(receiver, names);
            }
            resolved_ty(property_type, names);
            if let Some(receiver) = declared_receiver {
                resolved_ty(receiver, names);
            }
            resolved_ty(declared_property_type, names);
            inline_accessor_splice(getter_inline_splice, names);
        }
        crate::fir::FirPropertyReferenceTarget::Classifier {
            owner,
            property_type,
            ..
        } => {
            name(owner, names);
            resolved_ty(property_type, names);
        }
        crate::fir::FirPropertyReferenceTarget::Emitted {
            reflection_owner,
            property_type,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                resolved_ty(owner, names);
            }
            resolved_ty(property_type, names);
        }
        crate::fir::FirPropertyReferenceTarget::External {
            reflection_owner,
            getter,
            setter,
            property_type,
            setter_substitutions,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                resolved_ty(owner, names);
            }
            property_target(getter, names);
            if let Some(setter) = setter {
                property_target(setter, names);
            }
            resolved_ty(property_type, names);
            for substitution in setter_substitutions.iter_mut() {
                resolved_ty(&mut substitution.value, names);
                resolved_ty(&mut substitution.reified_runtime, names);
                for bound in substitution.additional_bounds.iter_mut() {
                    resolved_ty(bound, names);
                }
            }
        }
    }
}

pub(super) fn callee(callee: &mut Callee, names: &IdentityRemap<'_>) {
    match callee {
        Callee::ClassStatic { owner, .. }
        | Callee::ClassStaticWithDefaults { owner, .. }
        | Callee::ClassStaticDefault { owner, .. }
        | Callee::Static { owner, .. }
        | Callee::ValueClassAdapter { owner, .. }
        | Callee::Special { owner, .. } => name(owner, names),
        Callee::Intrinsic { operation, ret } => {
            *ret = ty(*ret, names);
            match operation {
                crate::ir::IrIntrinsic::EnumValueOf { classifier }
                | crate::ir::IrIntrinsic::EnumValues { classifier }
                | crate::ir::IrIntrinsic::EnumEntries { classifier }
                | crate::ir::IrIntrinsic::PrimitiveCompare {
                    operand: classifier,
                    ..
                }
                | crate::ir::IrIntrinsic::UnsignedCompare {
                    operand: classifier,
                }
                | crate::ir::IrIntrinsic::UnsignedToString { source: classifier }
                | crate::ir::IrIntrinsic::PrimitiveArrayNew {
                    element: classifier,
                }
                | crate::ir::IrIntrinsic::GeneratedPropertyEquals { ty: classifier }
                | crate::ir::IrIntrinsic::GeneratedPropertyHash { ty: classifier }
                | crate::ir::IrIntrinsic::GeneratedPropertyArrayToString { ty: classifier }
                | crate::ir::IrIntrinsic::TypeOf { ty: classifier }
                | crate::ir::IrIntrinsic::Ieee754Equals {
                    operand: classifier,
                } => *classifier = ty(*classifier, names),
                crate::ir::IrIntrinsic::Assert { .. }
                | crate::ir::IrIntrinsic::ArrayGet { .. }
                | crate::ir::IrIntrinsic::ArraySet
                | crate::ir::IrIntrinsic::ArraySize
                | crate::ir::IrIntrinsic::StringGet
                | crate::ir::IrIntrinsic::StringLength
                | crate::ir::IrIntrinsic::EnumOrdinal
                | crate::ir::IrIntrinsic::EnumName
                | crate::ir::IrIntrinsic::NullableAnyToString { .. }
                | crate::ir::IrIntrinsic::CoroutineContext => {}
            }
        }
        Callee::CrossFile {
            facade,
            params,
            ret,
            ..
        } => {
            name(facade, names);
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::Module { params, ret, .. } | Callee::DependencySupportEntry { params, ret, .. } => {
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::ModuleConstructorDefaultEntry {
            outer, params, ret, ..
        } => {
            if let Some(outer) = outer {
                *outer = ty(*outer, names);
            }
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::External {
            params,
            ret,
            substitutions,
            ..
        } => {
            tys(params, names);
            *ret = ty(*ret, names);
            for substitution in substitutions {
                substitution.value = ty(substitution.value, names);
                substitution.reified_runtime = ty(substitution.reified_runtime, names);
                tys(&mut substitution.additional_bounds, names);
            }
        }
        Callee::ModuleWithDefaults {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        }
        | Callee::ModuleDefaultEntry {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        } => {
            tys(params, names);
            *ret = ty(*ret, names);
            if let Some(receiver) = dispatch_receiver_ty {
                *receiver = ty(*receiver, names);
            }
        }
        Callee::Virtual { owner, params, .. } => {
            name(owner, names);
            if let Some((parameters, result)) = params {
                tys(parameters, names);
                *result = ty(*result, names);
            }
        }
        Callee::Super {
            qualifier,
            owner,
            dispatch_owner,
            params,
            ret,
            forwarder,
            ..
        } => {
            name(qualifier, names);
            name(owner, names);
            name(dispatch_owner, names);
            if let Some(forwarder) = forwarder {
                name(&mut forwarder.class, names);
                forwarder_results(&mut forwarder.results, names);
            }
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::Local { type_arguments, .. } | Callee::LocalWithDefaults { type_arguments, .. } => {
            tys(type_arguments, names);
        }
        Callee::LocalDefault(_) => {}
    }
}

pub(super) fn func_ref(reference: &mut crate::ir::FuncRef, names: &IdentityRemap<'_>) {
    reference
        .owner_class
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .call_owner
        .iter_mut()
        .for_each(|value| name(value, names));
    reference.reflection_target_ret_ty = reference
        .reflection_target_ret_ty
        .map(|value| ty(value, names));
    if let Some(parameters) = &mut reference.reflection_target_param_tys {
        tys(parameters, names);
    }
    tys(&mut reference.param_tys, names);
    reference.ret_ty = ty(reference.ret_ty, names);
    tys(&mut reference.target_param_tys, names);
    reference.target_ret_ty = ty(reference.target_ret_ty, names);
    reference.function_type = ty(reference.function_type, names);
    reference
        .unbox_params
        .iter_mut()
        .flatten()
        .for_each(|value| name(value, names));
    reference
        .box_ret
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .staticbound_recv_unbox
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .bound_context_unbox
        .iter_mut()
        .flatten()
        .for_each(|value| name(&mut value.value_class, names));
}
