use super::{IrExpr, IrFile};
use crate::default_call_operands::{DefaultCallOperand, DefaultOperandOrigin};
use krusty::fir::{ExternalCallableId, ExternalPropertyId};

/// Stable selected dependency identity used by realization diagnostics.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ExternalDependencyTarget {
    Callable(ExternalCallableId),
    Property(ExternalPropertyId),
    DispatchClassifier {
        target: ExternalCallableId,
        classifier: krusty::types::TypeName,
    },
}

impl From<ExternalCallableId> for ExternalDependencyTarget {
    fn from(target: ExternalCallableId) -> Self {
        Self::Callable(target)
    }
}

impl std::fmt::Display for ExternalDependencyTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Callable(target) => write!(formatter, "callable {}", target.raw()),
            Self::Property(target) => write!(formatter, "property {}", target.raw()),
            Self::DispatchClassifier { target, classifier } => write!(
                formatter,
                "callable {} dispatch classifier {}",
                target.raw(),
                classifier
            ),
        }
    }
}

/// Move checker-selected call facts to the concrete operation when a backend boundary wraps it.
pub(super) fn copy_call_facts(
    ir: &mut IrFile,
    source: krusty::ir::ExprId,
    target: krusty::ir::ExprId,
) {
    macro_rules! copy {
        ($field:ident) => {
            if let Some(value) = ir.$field.get(&source).cloned() {
                ir.$field.insert(target, value);
            }
        };
    }
    copy!(fir_origins);
    ir.copy_position(source, target);
    ir.copy_types(source, target);
    copy!(ext_call_source_receiver);
    copy!(dispatch_classes);
    copy!(call_declared_ret);
    copy!(call_declared_params);
    copy!(continuation_parameter_types);
    copy!(static_extension_receivers);
    copy!(call_inline_modifiers);
    copy!(reified_call_subst);
    if let Some(value) = ir.reified_markers.plugin_markers.get(&source).cloned() {
        ir.reified_markers.plugin_markers.insert(target, value);
    }
    copy!(inline_call_type_arguments);
    if let Some(value) = ir.declaration_argument_boundaries.remove(&source) {
        ir.declaration_argument_boundaries.insert(target, value);
    }
    if let Some(value) = ir.physical_call_parameters.remove(&source) {
        ir.physical_call_parameters.insert(target, value);
    }
    if let Some(value) = ir.suspend_calls.remove(&source) {
        ir.suspend_calls.insert(target, value);
    }
    // A suspension point identifies the selected call operation, not the semantic result wrapper.
    // Move this single-owner fact with the call, as `suspend_calls` does.
    if let Some(value) = ir.suspend_call_overridden_results.remove(&source) {
        ir.suspend_call_overridden_results.insert(target, value);
    }
    // So is the selection of an inline function: the lambdas the call inlines are arguments of the
    // operation, which the wrapper only coerces the result of.
    if ir.inline_call_sites.remove(&source) {
        ir.inline_call_sites.insert(target);
    }
}

#[derive(Debug)]
pub(crate) enum ExternalRealizationError {
    /// kotlinc's JVM lowering fails on the selected dependency declaration
    /// ([`krusty::kotlin_version::Quirk::JvmCompanionExtensionUseFromDependencyFailsToLower`]).
    KotlincCannotLower,
    Missing(ExternalDependencyTarget),
    Arguments {
        target: ExternalDependencyTarget,
        detail: String,
    },
}

/// What kotlinc 2.4's JVM lowering reports for a use of a dependency's companion extension.
pub(crate) const KOTLINC_COMPANION_EXTENSION_FAILURE: &str = "Backend Internal error: Exception during IR lowering of a use of a dependency's companion extension";

impl From<ExternalCallableId> for ExternalRealizationError {
    fn from(target: ExternalCallableId) -> Self {
        Self::Missing(ExternalDependencyTarget::Callable(target))
    }
}

impl From<ExternalDependencyTarget> for ExternalRealizationError {
    fn from(target: ExternalDependencyTarget) -> Self {
        Self::Missing(target)
    }
}

impl std::fmt::Display for ExternalRealizationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KotlincCannotLower => write!(formatter, "{KOTLINC_COMPANION_EXTENSION_FAILURE}"),
            Self::Missing(target) => write!(formatter, "{target}"),
            Self::Arguments { target, detail } => write!(formatter, "{target}: {detail}"),
        }
    }
}

pub(super) fn materialize_omitted_arguments(
    ir: &mut IrFile,
    parameters: &[krusty::types::Ty],
    supplied: Vec<krusty::ir::ExprId>,
    omitted: &[u32],
    target: ExternalCallableId,
) -> Result<Vec<krusty::ir::ExprId>, ExternalCallableId> {
    if omitted.windows(2).any(|pair| pair[0] >= pair[1])
        || omitted
            .last()
            .is_some_and(|parameter| *parameter as usize >= parameters.len())
    {
        return Err(target);
    }
    let mut supplied = supplied.into_iter();
    let mut arguments = Vec::with_capacity(parameters.len());
    for (parameter, ty) in parameters.iter().copied().enumerate() {
        if omitted.contains(&(parameter as u32)) {
            arguments.push(
                ir.add_expr(IrExpr::Const(krusty::ir::IrConst::zero_for_value_type(
                    ty.canonical_semantic(),
                ))),
            );
        } else {
            arguments.push(supplied.next().ok_or(target)?);
        }
    }
    if supplied.next().is_some() {
        return Err(target);
    }
    Ok(arguments)
}

pub(super) fn materialize_constructor_defaults(
    ir: &mut IrFile,
    parameters: &[krusty::types::Ty],
    mut supplied: Vec<krusty::ir::ExprId>,
    defaults: &[u32],
    prefix_count: u32,
    target: ExternalCallableId,
) -> Result<Vec<krusty::ir::ExprId>, ExternalCallableId> {
    // The compiler's leading operands (an inner class's enclosing instance) precede the source
    // parameters, which `parameters` and the omitted ordinals index.
    let prefix = prefix_count as usize;
    if supplied.len() < prefix {
        return Err(target);
    }
    let source = supplied.split_off(prefix);
    let mut arguments = supplied;
    arguments.extend(materialize_omitted_arguments(
        ir, parameters, source, defaults, target,
    )?);
    Ok(arguments)
}

/// Give each omitted argument's placeholder the zero of the slot the `$default` descriptor has for
/// it. A value class is declared by its own name but passed as its carrier, so a zero taken from
/// the declared type would be a `null` in a primitive slot.
pub(super) fn zero_placeholders_for_descriptor(
    ir: &mut IrFile,
    operands: &[DefaultCallOperand],
    descriptor: &str,
) -> Option<()> {
    let (slots, _) = krusty::jvm::names::parse_method_descriptor(descriptor)?;
    for (operand, slot) in operands.iter().zip(slots) {
        if operand.origin != DefaultOperandOrigin::Synthesized || operand.is_abi_suffix() {
            continue;
        }
        let slot = krusty::jvm::physical_type::descriptor_operand_ty(slot);
        if slot.is_jvm_scalar() {
            ir.exprs[operand.expression as usize] =
                IrExpr::Const(krusty::ir::IrConst::zero_for_value_type(slot));
        }
    }
    Some(())
}
