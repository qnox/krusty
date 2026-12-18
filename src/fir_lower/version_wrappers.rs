//! The bodies of an inline function's `@IntroducedAt` overloads.
//!
//! kotlinc publishes one deprecated overload for every release before a parameter was introduced
//! (see [`crate::ir::version_overloads`]). The overload of an `inline` function is itself inlined:
//! its body is the function expanded over the parameters the overload keeps and the declared
//! defaults of the ones it omits, which is exactly the expansion of a call that omits those
//! arguments. This module builds that call's expansion once for each overload through the common
//! inline splice, so the expansion's locals, frames and markers are the ones every other inlined
//! call has, and publishes it on the function. A target emits the body where it realizes the
//! overload and owns whatever its physical frame adds around it.

use crate::fir::{BodyOwnerId, CallableId, FirBody, ResolvedModuleIndex, SourceFileId};
use crate::ir::{ExprId, FunId, IrExpr, IrFile, IrVersionWrapper};

use super::{
    finish_callable_body, BodyLowering, BodyScopes, CallableBodyShape, FileLoweringContext,
    FirFileLoweringFailure, FirLoweringFailure,
};

/// Publish the overloads' bodies of every inline function this source declares whose parameters
/// version it.
pub(super) fn publish(
    index: &ResolvedModuleIndex,
    source: SourceFileId,
    ir: &mut IrFile,
    context: &mut FileLoweringContext,
) -> Result<(), FirFileLoweringFailure> {
    let mut candidates = ir
        .checked_callable_functions
        .iter()
        .map(|(&callable, &function)| (function, callable))
        .filter(|&(function, callable)| declares_wrappers(index, source, ir, function, callable))
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|&(function, _)| function);
    for (function, callable) in candidates {
        let plan = wrapper_plan(ir, function);
        let mut wrappers = Vec::with_capacity(plan.len());
        for (wrapper, overload) in plan.into_iter().enumerate() {
            let body = wrapper_body(
                index,
                ir,
                context,
                function,
                callable,
                (wrapper as u32, &overload.kept),
            )
            .map_err(FirFileLoweringFailure::Body)?;
            wrappers.push(IrVersionWrapper {
                kept: overload.kept,
                body,
            });
        }
        ir.facts_mut(function).version_wrappers = wrappers;
    }
    Ok(())
}

fn declares_wrappers(
    index: &ResolvedModuleIndex,
    source: SourceFileId,
    ir: &IrFile,
    function: FunId,
    callable: CallableId,
) -> bool {
    ir.inline_fns.contains(&function)
        && !ir.suspend_funs.contains(&function)
        && !ir.foreign_inline_templates.contains(&function)
        && ir.functions[function as usize].body.is_some()
        && index
            .callable(callable)
            .and_then(|header| index.declaration_anchor(header.declaration))
            .is_some_and(|anchor| anchor.source == source)
        && wrapper_plan(ir, function)
            .iter()
            .any(|overload| overload.kept.len() < ir.functions[function as usize].params.len())
}

fn wrapper_plan(
    ir: &IrFile,
    function: FunId,
) -> Vec<crate::ir::version_overloads::VersionOverload> {
    let versions = crate::ir::version_overloads::parameter_versions(ir, function);
    let spelled = versions.iter().map(Option::as_deref).collect::<Vec<_>>();
    crate::ir::version_overloads::plan(&spelled)
}

/// The expansion of `function` over the overload keeping `kept`. The overload omits parameters
/// the function must declare a default for: a versioned parameter without one is a frontend error,
/// so a function that holds none here is a failed expansion, not a body to leave out.
fn wrapper_body(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    context: &mut FileLoweringContext,
    function: FunId,
    callable: CallableId,
    (wrapper, kept): (u32, &[usize]),
) -> Result<ExprId, FirLoweringFailure> {
    let shape = &ir.functions[function as usize];
    let receiver = u32::from(shape.dispatch_receiver.is_some());
    let parameter_count = shape.params.len();
    let result = shape.ret;
    let name = ir.name_before_part_suffix(function);
    let Some(defaults) = ir.param_defaults(function) else {
        return Err(FirLoweringFailure::InlineExpansionDeclined(callable));
    };
    if (0..parameter_count).any(|parameter| {
        !kept.contains(&parameter) && defaults.get(parameter).copied().flatten().is_none()
    }) {
        return Err(FirLoweringFailure::InlineExpansionDeclined(callable));
    }
    let header = index
        .callable(callable)
        .ok_or(FirLoweringFailure::InlineExpansionDeclined(callable))?;
    // The overload is the caller of the expansion: it has the function's name and the function's
    // own frame of values, which the kept parameters are read from.
    let mut caller = FirBody::new(BodyOwnerId::from_raw(header.declaration.raw()));
    caller.set_debug_name(name);
    let mut lowering = BodyLowering::new(
        &caller,
        index,
        ir,
        receiver == 1,
        BodyScopes {
            capture_slots: Default::default(),
            local_callable_scopes: vec![Default::default()],
            published_local_callables: context.realizations.clone(),
        },
        &mut context.dependency_templates,
    );
    lowering.next_temporary = receiver
        + u32::try_from(parameter_count).map_err(|_| FirLoweringFailure::ValueIdentityOverflow)?;
    lowering.expansion_enclosure =
        Some(crate::ir::IrEnclosure::VersionWrapper { function, wrapper });
    let mut operands = Vec::with_capacity(parameter_count + usize::from(receiver == 1));
    if receiver == 1 {
        operands.push(Some(lowering.ir.add_expr(IrExpr::GetValue(0))));
    }
    for parameter in 0..parameter_count {
        operands.push(kept.contains(&parameter).then(|| {
            let value = receiver + parameter as u32;
            lowering.ir.add_expr(IrExpr::GetValue(value))
        }));
    }
    let lambdas = vec![None; operands.len()];
    let mut malformed = None;
    let first_generated = lowering.ir.exprs.len();
    let Some(expansion) = lowering.inline_same_file_call(
        &super::inlining::InlineCallee::Module(callable),
        function,
        &operands,
        &lambdas,
        &[],
        &mut malformed,
    ) else {
        return Err(malformed.unwrap_or(FirLoweringFailure::InlineExpansionDeclined(callable)));
    };
    lowering.settle_inline_expansion_positions(first_generated);
    lowering.ir.inline_regions.insert(expansion);
    let origin = crate::fir::OriginId::from_raw(0);
    finish_callable_body(
        lowering.ir,
        vec![expansion],
        result,
        true,
        CallableBodyShape::DECLARED,
        None,
        origin,
    )
}
