//! Direct Java SAM realizations of callable references through projected function types.

use krusty::backend::CheckedBackendCallables;
use krusty::fx_hash::HashMap;
use krusty::ir::{
    ExprId, FnParamInfo, FunId, IrCallableReference, IrCallableReferenceTarget, IrExpr, IrFile,
    IrGeneratedParameterRole, IrParameterCheck, IrParameterIdentity,
};
use krusty::lifting_provenance::LiftingCallableKind;
use krusty::types::Ty;

/// Record the projected conversions whose only operand is a callable reference. A reference
/// still used as a value elsewhere retains its carrier.
pub(super) fn conversions(ir: &IrFile) -> HashMap<ExprId, ExprId> {
    if !ir
        .reference
        .has(krusty::kotlin_version::Quirk::ProjectedSamUsesDirectLambda)
    {
        return HashMap::default();
    }
    let mut conversions = HashMap::default();
    for (expression, node) in ir.exprs.iter().enumerate() {
        let IrExpr::Lambda {
            captures,
            sam: Some(target),
            ..
        } = node
        else {
            continue;
        };
        let [reference] = captures.as_slice() else {
            continue;
        };
        if target.wraps_function_value
            && !target.kotlin_interface
            && !target.suspend
            && !target.source_suspend
            && !target.nullable
            && target.contravariant_parameters.contains(&true)
            && matches!(ir.expr(*reference), IrExpr::CallableReference(_))
        {
            conversions.insert(*reference, expression as ExprId);
        }
    }

    // One expression may be shared after a rewrite. Check every operand before removing it.
    for expression in 0..ir.exprs.len() as ExprId {
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
            if conversions
                .get(&child)
                .is_some_and(|&owner| owner != expression)
            {
                conversions.remove(&child);
            }
        });
    }
    conversions
}

pub(super) fn realize(
    ir: &mut IrFile,
    callables: &CheckedBackendCallables,
    expression: ExprId,
    conversion: ExprId,
    reference: &IrCallableReference,
) -> bool {
    if matches!(reference.target, IrCallableReferenceTarget::Property(_)) {
        return false;
    }
    let IrExpr::Lambda {
        impl_fn: forwarding,
        sam: Some(target),
        ..
    } = ir.expr(conversion).clone()
    else {
        return false;
    };
    let Some((implementation, captures, arity)) = ir.reference_as_lambda_implementation(expression)
    else {
        return false;
    };
    let arity = u8::try_from(arity).expect("a SAM reference has a checked invocation arity");
    publish_parameters(ir, implementation, reference);

    // The projected function type has already selected the argument adaptation. Use that
    // implementation directly and give it the method's result convention.
    let mut target = target;
    target.wraps_function_value = false;
    if target.declared_result == Ty::Unit {
        ir.functions[implementation as usize].ret = Ty::Unit;
    }
    ir.lambda_sam_signature.insert(
        implementation,
        (target.declared_parameters.clone(), target.declared_result),
    );

    let name = match &reference.target {
        IrCallableReferenceTarget::Module(callable) => ir
            .referenced_module_callables
            .get(callable)
            .map(|declaration| declaration.name.clone()),
        IrCallableReferenceTarget::External { declaration, .. } => callables
            .callable(*declaration)
            .map(|callable| callable.name.as_str().into()),
        IrCallableReferenceTarget::Local { name, .. } => Some(name.clone()),
        IrCallableReferenceTarget::FunctionInvoke => Some("invoke".into()),
        IrCallableReferenceTarget::Classifier {
            operation: krusty::ir::IrClassifierCallable::EnumValueOf,
            ..
        } => Some("valueOf".into()),
        _ => None,
    };
    // A named reference consumes the adapter's source position, but uses the referenced
    // declaration name in the shared lifting sequence.
    if let Some((sequence, mut site)) = ir.lifted_functions.remove(&forwarding) {
        if let (Some(name), Some(step)) = (name, site.path.last_mut()) {
            let entry = ir
                .lifting_sequences
                .get_mut(&sequence)
                .and_then(|entries| entries.get_mut(&step.position))
                .expect("a lifting site has a registered sequence position");
            step.kind = LiftingCallableKind::SamReference;
            step.name = Some(name.clone());
            entry.kind = step.kind;
            entry.name = Some(name);
        }
        ir.lifted_functions.insert(implementation, (sequence, site));
    }
    ir.lambda_origins.remove(&forwarding);
    ir.inline_only_fns.insert(forwarding);
    ir.exprs[conversion as usize] = IrExpr::Lambda {
        impl_fn: implementation,
        arity,
        captures,
        sam: Some(target),
        inline_body: None,
    };
    ir.exprs[expression as usize] = IrExpr::UnitInstance;
    true
}

/// The rich reference adapter declares its bound contexts, receiver and invocation parameters.
/// A local target can also contribute closure captures, which keep their existing identities and
/// do not get the checks of parameters declared by the adapter.
fn publish_parameters(ir: &mut IrFile, implementation: FunId, reference: &IrCallableReference) {
    let ordinary_captures = reference.captures.len();
    let bound_contexts = reference.bound_context_slots().end;
    let captured = ordinary_captures + usize::from(reference.bound_receiver.is_some());
    let captured_identities = match reference.target {
        IrCallableReferenceTarget::Local { function, .. } => {
            super::lifted_capture_identities(ir, function)
        }
        _ => None,
    };
    let mut parameters = Vec::new();
    let mut checks = Vec::new();
    let function = &ir.functions[implementation as usize];
    for (index, &parameter_type) in function.params.iter().enumerate() {
        let ordinal = index as u32;
        let (identity, declared) = if index < bound_contexts {
            (
                IrParameterIdentity::generated(
                    IrGeneratedParameterRole::Positional { ordinal },
                    Some(format!("c{ordinal}")),
                ),
                true,
            )
        } else if index < ordinary_captures {
            (
                captured_identities
                    .as_ref()
                    .and_then(|identities| identities.get(index - bound_contexts))
                    .map(|&identity| identity.clone())
                    .unwrap_or_else(|| {
                        IrParameterIdentity::generated(
                            IrGeneratedParameterRole::Positional { ordinal },
                            None,
                        )
                    }),
                false,
            )
        } else if index < captured {
            (
                IrParameterIdentity::generated(
                    IrGeneratedParameterRole::ReferenceBoundReceiver,
                    Some("receiver".into()),
                ),
                true,
            )
        } else {
            (
                IrParameterIdentity::generated(
                    IrGeneratedParameterRole::ReferenceInvokeValue {
                        ordinal: (index - captured) as u32,
                    },
                    None,
                ),
                true,
            )
        };
        let ty = index
            .checked_sub(captured)
            .and_then(|ordinal| reference.adapter_input_types.get(ordinal))
            .copied()
            .unwrap_or(parameter_type);
        parameters.push(identity);
        checks.push(
            (declared && crate::parameter_assertions::requires_reference_guard(ir, ty))
                .then_some(IrParameterCheck::NonNull),
        );
    }
    ir.functions[implementation as usize].param_checks = checks;
    ir.facts_mut(implementation).params = Some(FnParamInfo::identities(parameters));
    ir.lambda_own_params_from
        .insert(implementation, captured as u32);
    ir.facts_mut(implementation).debug_locals = true;
}
