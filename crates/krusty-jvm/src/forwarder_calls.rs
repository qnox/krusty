//! The JVM signature of the forwarder a call enters, where it is not the one its Kotlin types give:
//! the forwarder of `MutableCollection<Int>.remove` takes a box, as every override of that member
//! does.

use krusty::backend::BackendModuleFacts;
use krusty::fir::{ResolvedDelegatedMember, ResolvedDelegatedMemberId};
use krusty::ir::{
    Callee, ExprId, FunId, IrExpr, IrFile, IrFunctionOverride, IrReferencedForwarder,
    IrSuperCallKind, IrVirtualTarget,
};
use krusty::jvm::classpath::Classpath;
use krusty::types::TypeName;

use crate::collection_boxed_parameters::box_int_carried_forwarder_parameter;

/// What decides the JVM signature of an interface-delegation forwarder of any file of the module.
#[derive(Clone, Copy)]
pub(crate) struct ForwarderSignatures<'a> {
    pub(crate) classpath: &'a Classpath,
    pub(crate) module: &'a BackendModuleFacts,
}

impl ForwarderSignatures<'_> {
    /// Whether the forwarder's one parameter is a box, as every override of the member has it.
    pub(crate) fn boxes_parameter(self, ir: &IrFile, forwarder: &IrReferencedForwarder) -> bool {
        let mut physical = forwarder.parameters.clone();
        box_int_carried_forwarder_parameter(ir, self.classpath, &mut physical, || {
            realized_declarations(ir, self.module, forwarder.class, forwarder.member, None)
        });
        physical != forwarder.parameters
    }
}

/// Give each call into a function forwarder the parameters its JVM method declares. The call keeps
/// the Kotlin ones, by which the method is named.
pub(crate) fn realize_parameters(
    ir: &mut IrFile,
    classpath: &Classpath,
    module: &BackendModuleFacts,
) {
    for raw in 0..ir.exprs.len() {
        let IrExpr::Call { callee, .. } = &ir.exprs[raw] else {
            continue;
        };
        let (params, class, member, function) = match &**callee {
            Callee::Super {
                kind: IrSuperCallKind::Function,
                forwarder: Some(forwarder),
                params,
                ..
            } => (
                params,
                forwarder.class,
                forwarder.member,
                forwarder.function,
            ),
            Callee::Virtual {
                owner,
                params: Some((params, _)),
                target: Some(IrVirtualTarget::DelegatedFunction { member, .. }),
                ..
            } => (params, *owner, *member, None),
            _ => continue,
        };
        let mut physical = params.clone();
        box_int_carried_forwarder_parameter(ir, classpath, &mut physical, || {
            realized_declarations(ir, module, class, member, function)
        });
        if physical != *params {
            ir.call_declared_params
                .insert(raw as ExprId, physical.into_boxed_slice());
        }
    }
}

/// The declarations the forwarder `member` of `class` realizes: this file's override edges where
/// `function` is its method here, the module's declaration records otherwise.
pub(crate) fn realized_declarations(
    ir: &IrFile,
    module: &BackendModuleFacts,
    class: TypeName,
    member: ResolvedDelegatedMemberId,
    function: Option<FunId>,
) -> Vec<IrFunctionOverride> {
    if let Some(function) = function {
        return ir
            .function_overrides
            .get(&class)
            .into_iter()
            .flatten()
            .filter(|edge| edge.implementation_function == Some(function))
            .cloned()
            .collect();
    }
    module
        .source_class_members(class)
        .and_then(|members| {
            members
                .interface_delegations
                .get(member.delegation as usize)?
                .members
                .get(member.member as usize)
        })
        .into_iter()
        .filter_map(|member| match member {
            ResolvedDelegatedMember::Function(function) => Some(function),
            ResolvedDelegatedMember::Property(_) => None,
        })
        .flat_map(|function| IrFunctionOverride::from_delegated_function(class, function, None))
        .collect()
}
