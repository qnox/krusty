//! Stable provider projection for value-class adaptation of inherited default calls.

use krusty::fir::{CallableId, ResolvedFunctionOverrideTarget};
use krusty::ir::{Callee, ExprId, IrConst, IrExpr, IrFile, IrGenericSig, ValueClassAdapter};
use krusty::types::{Ty, TypeName};

pub(super) fn module_provider(
    target: CallableId,
    provider: ResolvedFunctionOverrideTarget,
) -> CallableId {
    let ResolvedFunctionOverrideTarget::Module(provider) = provider else {
        panic!("external inherited-default call for {target:?} survived JVM realization");
    };
    provider
}

/// The class declaring the default provider of an inherited-default call.
pub(super) fn provider_owner(ir: &IrFile, callee: &Callee) -> Option<TypeName> {
    let Callee::ModuleWithDefaults {
        target,
        default_provider,
        ..
    } = callee
    else {
        return None;
    };
    let provider = module_provider(*target, *default_provider);
    ir.referenced_module_callables.get(&provider)?.owner
}

pub(super) fn supplied_provider_parameters<'a>(
    ir: &'a IrFile,
    target: CallableId,
    provider: ResolvedFunctionOverrideTarget,
    omitted: &'a [u32],
) -> impl Iterator<Item = Ty> + 'a {
    let provider = module_provider(target, provider);
    let callable = ir
        .referenced_module_callables
        .get(&provider)
        .expect("an inherited module default provider must retain its IR callable");
    callable
        .parameters
        .iter()
        .enumerate()
        .filter_map(move |(ordinal, &ty)| {
            // The `$default` stub takes this parameter boxed, supplied or not.
            if omitted.contains(&(ordinal as u32)) {
                return None;
            }
            let boxed = callable
                .default_parameters
                .contains(&ordinal)
                .then(|| super::provider_default_stub_value_class_box(ir, ty))
                .flatten();
            Some(boxed.map_or(ty, Ty::nullable))
        })
}

/// Determine the boxed type from the source parameter, before lowering erased its bound.
pub(super) fn source_parameter_box(
    under: &super::Under,
    physical: Ty,
    index: usize,
    generic: Option<&IrGenericSig>,
    member: Option<&(Vec<Ty>, Ty)>,
) -> Option<Ty> {
    if super::vc_underlying_nullable(&physical, under) {
        return Some(physical);
    }
    let semantic = generic
        .map(|signature| &signature.params)
        .or_else(|| member.map(|(parameters, _)| parameters))
        .and_then(|parameters| parameters.get(index))
        .copied()
        .unwrap_or(physical);
    super::representation::scalar_value_class_bound_box(semantic, under)
}

/// Materialize operands for a value class's static implementation and its optional stub.
pub(super) fn impl_arguments(
    ir: &mut IrFile,
    receiver: ExprId,
    args: Vec<Option<ExprId>>,
    parameters: &[Ty],
    stub_boxed: &[(usize, Ty)],
    extension_receiver: bool,
) -> (Vec<ExprId>, Vec<i32>) {
    let extension_prefix = usize::from(extension_receiver);
    let mut masks = if args.iter().any(Option::is_none) {
        let logical_count = args.len().saturating_sub(extension_prefix);
        vec![0i32; logical_count.div_ceil(32).max(1)]
    } else {
        Vec::new()
    };
    let mut physical = Vec::with_capacity(1 + args.len());
    physical.push(receiver);
    for (argument, &carrier) in args.into_iter().zip(parameters.iter().skip(1)) {
        let value = match argument {
            Some(argument) => argument,
            None => {
                let index = physical.len();
                let stub = stub_boxed
                    .iter()
                    .find_map(|&(parameter, ty)| (parameter == index).then_some(ty))
                    .unwrap_or(carrier);
                if let Some(logical) = (index - 1).checked_sub(extension_prefix) {
                    masks[logical / 32] |= (1u32 << (logical % 32)) as i32;
                }
                crate::default_parameter_representation::boxed_scalar_zero(
                    ir,
                    carrier,
                    stub,
                    |owner, _| Callee::ValueClassAdapter {
                        adapter: ValueClassAdapter::Box,
                        owner,
                    },
                )
                .unwrap_or_else(|| {
                    let placeholder_ty =
                        crate::default_parameter_representation::omitted_placeholder_ty(
                            carrier, stub,
                        );
                    ir.add_expr(IrExpr::Const(IrConst::zero_for_value_type(placeholder_ty)))
                })
            }
        };
        physical.push(value);
    }
    (physical, masks)
}
