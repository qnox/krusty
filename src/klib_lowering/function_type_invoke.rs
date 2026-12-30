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
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::function_classifiers::function_classifier_identity;
use crate::metadata::id_signature::KlibPublicIdSignature;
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
#[derive(Clone, Copy)]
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
    /// The function classifier's `invoke` that `signature` names, when it names one.
    fn of(
        declarations: &dyn SymbolSource,
        signature: &KlibPublicIdSignature,
    ) -> Result<Option<Self>, KlibBodyDeclineReason> {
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
            implementation_forwarder: None,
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

/// Whether the overridden `symbol` is the `invoke` a function classifier declares.
pub(super) fn names_function_invoke(symbol: &KlibIrSymbol) -> bool {
    matches!(&symbol.signature, KlibIrSignature::Public(signature)
        if function_invocation_arity(signature)
            .or_else(|| suspend_function_invocation_arity(signature))
            .is_some())
}

/// The `invoke` declarations of function classifiers the overridden `symbol`, named by a body of
/// `module`, stands for: itself, or those a fake override no library serializes inherits from the
/// function type its class implements (`class Doubler : IntFunction` for `IntFunction : (Int) -> Int`).
pub(crate) fn invoke_signatures(
    bodies: &KlibDeclarationBodies,
    module: &str,
    symbol: &KlibIrSymbol,
) -> Vec<KlibPublicIdSignature> {
    if let (true, KlibIrSignature::Public(signature)) =
        (names_function_invoke(symbol), &symbol.signature)
    {
        return vec![signature.clone()];
    }
    match crate::klib_libraries::member_signature(&symbol.signature) {
        Some(declaration) => bodies.inherited_function_classifier_members(module, &declaration),
        None => Vec::new(),
    }
}

/// The function classifiers' `invoke` declarations the `overridden` symbols of a body of `module`
/// stand for. The checker records their builtin implementation facts with the members its walk
/// reaches, so the edges published for them have the facts every external member of checked IR
/// carries.
pub(crate) fn invoke_targets<'a>(
    declarations: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    module: &str,
    overridden: impl IntoIterator<Item = &'a KlibIrSymbol>,
) -> Result<Vec<ExternalCallableId>, &'static str> {
    let mut targets = Vec::new();
    for symbol in overridden {
        for signature in invoke_signatures(bodies, module, symbol) {
            let invoke = FunctionTypeInvoke::of(declarations, &signature)
                .map_err(|_| "a function classifier declares no single invoke with an identity")?;
            targets.extend(invoke.map(|invoke| invoke.target));
        }
    }
    Ok(targets)
}

/// Whether the function classifier `invoke` that `signature` names takes `parameters` parameters.
fn member_takes_invoke_arity(signature: &KlibPublicIdSignature, parameters: usize) -> bool {
    function_invocation_arity(signature)
        .or_else(|| suspend_function_invocation_arity(signature))
        .is_some_and(|arity| arity == parameters)
}

/// Publish the edge of `member` to each function classifier `invoke` the `overridden` symbols of a
/// body of `module` stand for.
pub(super) fn publish_overrides(
    declarations: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    module: &str,
    ir: &mut IrFile,
    overridden: &[KlibIrSymbol],
    member: InvokeImplementation<'_>,
) -> Result<(), KlibBodyDeclineReason> {
    for symbol in overridden {
        for signature in invoke_signatures(bodies, module, symbol) {
            // A class implementing several function types inherits one `invoke` per arity; a
            // member overrides only the one that takes its own parameters.
            if !member_takes_invoke_arity(&signature, member.parameters.len()) {
                continue;
            }
            publish_signature(declarations, ir, &signature, member)?;
        }
    }
    Ok(())
}

/// Publish the edge of `member` to the function classifier `invoke` that `signature` names.
pub(super) fn publish_signature(
    declarations: &dyn SymbolSource,
    ir: &mut IrFile,
    signature: &KlibPublicIdSignature,
    member: InvokeImplementation<'_>,
) -> Result<(), KlibBodyDeclineReason> {
    match FunctionTypeInvoke::of(declarations, signature)? {
        Some(invoke) => invoke.publish(ir, member),
        None => Ok(()),
    }
}
