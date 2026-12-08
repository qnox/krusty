//! Resolve authenticated source atomic calls to the property storage they designate.

use crate::fir::FirPropertyReferenceTarget;
use crate::ir::{
    Callee, ExprId, IrAtomicFieldStorage, IrCheckedOperation, IrExpr, IrFile, IrLocalPropertyLayout,
};
use crate::libraries::SemanticPlatform;

pub(crate) fn realize_source_atomic_fields(
    ir: &mut IrFile,
    platform: &dyn SemanticPlatform,
) -> Result<(), String> {
    let Some(intrinsics) = platform
        .klib_dependency_body_facts()
        .map(|facts| facts.intrinsics())
    else {
        return Ok(());
    };
    if !intrinsics.has_atomic_fields() {
        return Ok(());
    }
    let mut seen = crate::fx_hash::HashSet::default();
    let emitted = super::enums::emitted_use_roots(ir)
        .into_iter()
        .flat_map(|root| crate::ir::value_namespace_expressions(ir, root))
        .filter(|&site| seen.insert(site))
        .collect::<Vec<_>>();
    for site in emitted {
        let IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
            ..
        } = ir.expr(site)
        else {
            continue;
        };
        let Callee::External {
            target,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            continue;
        };
        let Some(operation) = platform
            .external_callable(*target)
            .and_then(|callable| callable.dependency_callable)
            .and_then(|identity| intrinsics.atomic_field(&identity))
        else {
            continue;
        };
        let (reference, operands) = match (
            *dispatch_receiver,
            args.as_slice(),
            extension_receiver_parameter,
        ) {
            (Some(reference), operands, None) => (reference, operands),
            (None, [reference, operands @ ..], Some(0)) => (*reference, operands),
            _ => return Err("an atomic field call has no checked property receiver".into()),
        };
        if operands.len() != operation.operands() {
            return Err("an atomic field call has an invalid operand list".into());
        }
        let storage = designated_static_field(ir, reference)?;
        ir.exprs[site as usize] = IrExpr::Checked(Box::new(IrCheckedOperation::AtomicField {
            operation,
            storage: IrAtomicFieldStorage::Static(storage),
            operands: operands.to_vec(),
        }));
    }
    Ok(())
}

fn designated_static_field(ir: &IrFile, reference: ExprId) -> Result<u32, String> {
    let IrExpr::Checked(operation) = ir.expr(reference) else {
        return Err("an atomic field call requires a checked property reference".into());
    };
    let IrCheckedOperation::PropertyReference {
        target:
            FirPropertyReferenceTarget::Module(property)
            | FirPropertyReferenceTarget::SpecializedModule { property, .. },
        dispatch_receiver: None,
        extension_receiver: None,
        context_arguments,
        mutable: true,
        ..
    } = &**operation
    else {
        return Err("an atomic field call requires a mutable property with static storage".into());
    };
    let Some(IrLocalPropertyLayout::TopLevelStorage {
        storage,
        setter: None,
        ..
    }) = ir
        .local_property_layouts
        .get(property)
        .filter(|_| context_arguments.is_empty())
    else {
        return Err("an atomic field call requires an ordinary backing slot".into());
    };
    Ok(*storage)
}
