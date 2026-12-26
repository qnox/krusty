//! The override edge a class member draws to the `invoke` of a function type its class implements.
//!
//! The language declares `invoke` on each function classifier and no library serializes it, so a
//! member that overrides it has no provider record to publish an edge from. A backend dispatches a
//! function value through the classes that implement its function type, so each such class needs
//! this edge as a source class has it.

use super::decline::KlibBodyDeclineReason;
use super::klib_types::{function_invocation_arity, suspend_function_invocation_arity};
use crate::fir::{ExternalCallableId, ResolvedFunctionOverrideTarget, ResolvedParameterIdentity};
use crate::ir::{FunId, IrFile, IrFunctionOverride};
use crate::libraries::function_classifiers::function_classifier_identity;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol};
use crate::symbol_source::SymbolSource;
use crate::types::{SemanticCallRole, Ty, TypeName};

/// The `invoke` a function classifier declares, as an overriding member sees it.
pub(super) struct FunctionTypeInvoke {
    target: ExternalCallableId,
    owner: TypeName,
    declared_parameters: Vec<Ty>,
    declared_result: Ty,
    parameter_identities: Vec<ResolvedParameterIdentity>,
}

/// What a member that overrides the function type's `invoke` declares for itself.
pub(super) struct InvokeImplementation<'a> {
    /// The implementation's own declaration, or `None` when an edge names the overridden
    /// declaration for both sides.
    pub(super) implementation: Option<ResolvedFunctionOverrideTarget>,
    pub(super) function: Option<FunId>,
    pub(super) owner: TypeName,
    pub(super) name: &'a str,
    pub(super) parameters: &'a [Ty],
    pub(super) parameter_identities: &'a [ResolvedParameterIdentity],
    pub(super) result: Ty,
    pub(super) suspend: bool,
}

impl FunctionTypeInvoke {
    /// The function classifier's `invoke` that `overridden` names, when it names one.
    pub(super) fn of(
        declarations: &dyn SymbolSource,
        overridden: &KlibIrSymbol,
    ) -> Result<Option<Self>, KlibBodyDeclineReason> {
        let KlibIrSignature::Public(signature) = &overridden.signature else {
            return Ok(None);
        };
        let (arity, suspend) = match (
            function_invocation_arity(signature),
            suspend_function_invocation_arity(signature),
        ) {
            (Some(arity), _) => (arity, false),
            (None, Some(arity)) => (arity, true),
            (None, None) => return Ok(None),
        };
        let owner = function_classifier_identity(arity, suspend);
        let missing = |what: &str| {
            KlibBodyDeclineReason::SignatureMismatch(format!(
                "a function classifier's invoke has no {what}"
            ))
        };
        let classifier = declarations
            .classifier(owner)
            .ok_or_else(|| missing("declaration"))?;
        let [invoke] = classifier
            .declared_callables
            .get("invoke")
            .map(|callables| callables.functions())
            .unwrap_or_default()
        else {
            return Err(missing("single declaration"));
        };
        if invoke.callable.semantic_role != Some(SemanticCallRole::KotlinFunctionInvoke) {
            return Err(missing("function invocation role"));
        }
        let target = invoke
            .callable
            .external_identity
            .ok_or_else(|| missing("identity"))?;
        let (declared_parameters, declared_result) =
            crate::symbol_source::realized_declaration_signature(declarations, target)
                .ok_or_else(|| missing("realization"))?;
        Ok(Some(Self {
            target,
            owner,
            declared_parameters: declared_parameters.to_vec(),
            declared_result,
            parameter_identities: invoke.call_sig.parameter_identities.to_vec(),
        }))
    }

    /// Publish the edge by which `member` overrides this `invoke`, with the builtin implementation
    /// facts its target declaration carries into the unit, as a checked source override's do. The
    /// member overrides it at the types the function type is applied to, which a function type
    /// fixes to the member's own.
    pub(super) fn publish(
        &self,
        ir: &mut IrFile,
        member: InvokeImplementation<'_>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let owner = member.owner;
        let edge = self.edge(member);
        ir.function_overrides.entry(owner).or_default().push(edge);
        Ok(())
    }

    fn edge(&self, member: InvokeImplementation<'_>) -> IrFunctionOverride {
        IrFunctionOverride {
            implementation: member
                .implementation
                .unwrap_or(ResolvedFunctionOverrideTarget::External(self.target)),
            implementation_function: member.function,
            implementation_owner: member.owner,
            overridden: ResolvedFunctionOverrideTarget::External(self.target),
            overridden_owner: self.owner,
            overridden_semantic_role: Some(SemanticCallRole::KotlinFunctionInvoke),
            collection_barrier: None,
            overridden_is_interface: true,
            name: member.name.to_owned(),
            declared_parameters: self.declared_parameters.clone(),
            declared_result: self.declared_result,
            applied_parameters: member.parameters.to_vec(),
            applied_result: member.result,
            implementation_parameters: member.parameters.to_vec(),
            implementation_parameter_identities: member.parameter_identities.to_vec(),
            overridden_parameter_identities: self.parameter_identities.clone(),
            implementation_result: member.result,
            suspend: member.suspend,
            has_kotlin_superclass_override: false,
            depth: 0,
        }
    }
}

/// The function classifier's `invoke` declaration the overridden `symbol` names, when it names
/// one. The checker records its builtin implementation facts with the members its walk reaches,
/// so the edge published for it has the facts every external member of checked IR carries.
pub(crate) fn invoke_target(
    declarations: &dyn SymbolSource,
    symbol: &KlibIrSymbol,
) -> Result<Option<ExternalCallableId>, &'static str> {
    FunctionTypeInvoke::of(declarations, symbol)
        .map(|invoke| invoke.map(|invoke| invoke.target))
        .map_err(|_| "a function classifier declares no single invoke with an identity")
}

/// Publish the edge of `member`, when `overridden` names the `invoke` of a function type.
pub(super) fn publish_override(
    declarations: &dyn SymbolSource,
    ir: &mut IrFile,
    overridden: &KlibIrSymbol,
    member: InvokeImplementation<'_>,
) -> Result<(), KlibBodyDeclineReason> {
    match FunctionTypeInvoke::of(declarations, overridden)? {
        Some(invoke) => invoke.publish(ir, member),
        None => Ok(()),
    }
}
