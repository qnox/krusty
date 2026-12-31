//! The JVM signature of the forwarder a `super` call enters, where it is not the one its Kotlin
//! types give: the forwarder of `MutableCollection<Int>.remove` takes a box, as every override of
//! that member does.

use krusty::backend::BackendModuleFacts;
use krusty::fir::ResolvedDelegatedMember;
use krusty::ir::IrSuperForwarder;
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrFunctionOverride, IrSuperCallKind};
use krusty::jvm::classpath::Classpath;

use crate::collection_boxed_parameters::box_int_carried_forwarder_parameter;

/// Give each `super` call into a function forwarder the parameters its JVM method declares. The
/// call keeps the Kotlin ones, by which the method is named.
pub(crate) fn realize_parameters(
    ir: &mut IrFile,
    classpath: &Classpath,
    module: &BackendModuleFacts,
) {
    for raw in 0..ir.exprs.len() {
        let IrExpr::Call { callee, .. } = &ir.exprs[raw] else {
            continue;
        };
        let Callee::Super {
            kind: IrSuperCallKind::Function,
            forwarder: Some(forwarder),
            params,
            ..
        } = &**callee
        else {
            continue;
        };
        let mut physical = params.clone();
        box_int_carried_forwarder_parameter(ir, classpath, &mut physical, || {
            realized_declarations(ir, module, forwarder)
        });
        if physical != *params {
            ir.call_declared_params
                .insert(raw as ExprId, physical.into_boxed_slice());
        }
    }
}

/// The declarations `forwarder` realizes: this file's override edges where it declares the class,
/// the module's declaration records otherwise.
fn realized_declarations(
    ir: &IrFile,
    module: &BackendModuleFacts,
    forwarder: &IrSuperForwarder,
) -> Vec<IrFunctionOverride> {
    if let Some(function) = forwarder.function {
        return ir
            .function_overrides
            .get(&forwarder.class)
            .into_iter()
            .flatten()
            .filter(|edge| edge.implementation_function == Some(function))
            .cloned()
            .collect();
    }
    module
        .source_class_members(forwarder.class)
        .and_then(|members| {
            members
                .interface_delegations
                .get(forwarder.member.delegation as usize)?
                .members
                .get(forwarder.member.member as usize)
        })
        .into_iter()
        .filter_map(|member| match member {
            ResolvedDelegatedMember::Function(function) => Some(function),
            ResolvedDelegatedMember::Property(_) => None,
        })
        .flat_map(|function| {
            IrFunctionOverride::from_delegated_function(forwarder.class, function, None)
        })
        .collect()
}
