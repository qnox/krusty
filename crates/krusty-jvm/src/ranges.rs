//! JVM realization of backend-neutral checked range construction.

use std::sync::Arc;

use krusty::fir::{FirRangeOperation, SyntheticOriginKind};
use krusty::ir::{Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrNodeOrigin, IrTypeOp};
use krusty::jvm::{classpath::Classpath, jvm_libraries::JvmLibraries};
use krusty::types::Ty;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum RangeRealizationFailure {
    Initialization(krusty::libraries::PlatformInitializationError),
    Operation(RangeOperationFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RangeOperationFailure {
    expression: ExprId,
    operation: FirRangeOperation,
    start: Ty,
    end: Ty,
}

/// Realize the exact checked range operation selected by the frontend. The runtime provider owns
/// JVM class names, descriptors, helper facades, and synthetic constructor slots; this pass does no
/// lookup or overload selection.
pub(super) fn realize(
    ir: &mut IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    classpath: Arc<Classpath>,
) -> Result<(), RangeRealizationFailure> {
    krusty::backend::counted_loops::realize(ir, callables, classifiers, COUNTED_LOOPS);
    let runtime = JvmLibraries::new(classpath).map_err(RangeRealizationFailure::Initialization)?;
    let expression_count = ir.exprs.len();
    for expression in 0..expression_count {
        let IrExpr::Checked(checked_op) = ir.exprs[expression].clone() else {
            continue;
        };
        let IrCheckedOperation::RangeConstruction {
            operation,
            start,
            start_type,
            end,
            end_type,
            result,
            declaration,
            ..
        } = *checked_op
        else {
            continue;
        };
        let failure = RangeRealizationFailure::Operation(RangeOperationFailure {
            expression: expression as ExprId,
            operation,
            start: start_type,
            end: end_type,
        });
        let Some(construction) = runtime.range_construction(start_type, end_type) else {
            let Some(target) = declaration else {
                return Err(failure);
            };
            let Some(callable) = callables.callable(target) else {
                return Err(failure);
            };
            if callable.kind == krusty::libraries::ExternalCallableKind::Member
                && callable.inline.can_inline()
            {
                ir.exprs[expression] = IrExpr::Call {
                    callee: Box::new(Callee::External {
                        target,
                        default_provider: None,
                        params: vec![end_type],
                        ret: result,
                        substitutions: Vec::new(),
                        defaults: Vec::new(),
                        extension_receiver_parameter: None,
                        operator: None,
                    }),
                    dispatch_receiver: Some(start),
                    args: vec![end],
                };
                ir.ext_call_source_receiver
                    .insert(expression as ExprId, start_type);
                ir.external_inline_expansions
                    .remove(&(expression as ExprId));
                // This `Callee::External` call will be bytecode-inlined directly rather than expanded
                // in place in IR, so drop any `InlinedCall` provenance carried from the range node.
                clear_inlined_call_origin(ir, expression as ExprId);
                continue;
            }
            return Err(failure);
        };
        let physical_result = construction.result;
        let (physical, declared_parameters) = match operation {
            FirRangeOperation::Through => {
                let start = coerce(
                    ir,
                    expression as ExprId,
                    start,
                    start_type,
                    construction.elem,
                );
                let end = coerce(ir, expression as ExprId, end, end_type, construction.elem);
                if let Some(callable) = construction.through_static {
                    static_call(callable, start, end)
                } else {
                    let mut arguments = vec![start, end];
                    for _ in 0..construction.through.trailing_nulls {
                        let null = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Null));
                        // The constructor's synthetic marker is generated code of the call.
                        ir.mark_positionless(null);
                        arguments.push(null);
                    }
                    let construction = IrExpr::New {
                        internal: krusty::types::type_name(&construction.through.internal),
                        args: arguments,
                        ctor_params: None,
                        declared_params: None,
                        ctor_desc: Some(construction.through.ctor_desc.into_boxed_str()),
                        external_target: None,
                        defaults: Box::new([]),
                        default_prefix_count: 0,
                    };
                    (construction, None)
                }
            }
            FirRangeOperation::OpenEnd | FirRangeOperation::Until => {
                let callable = construction.until.ok_or_else(|| failure.clone())?;
                let [param_start, param_end] = callable.params.as_slice() else {
                    return Err(failure);
                };
                let start = coerce(ir, expression as ExprId, start, start_type, *param_start);
                let end = coerce(ir, expression as ExprId, end, end_type, *param_end);
                static_call(callable, start, end)
            }
            // `downTo` is an ordinary provider-selected extension call and must not arrive as a
            // compiler-supplied range-construction operation.
            FirRangeOperation::DownTo => return Err(failure),
        };
        let call = if physical_result == result {
            ir.exprs[expression] = physical;
            expression as ExprId
        } else {
            let physical = ir.add_expr(physical);
            copy_expression_facts(ir, expression as ExprId, physical);
            ir.exprs[expression] = IrExpr::type_op(IrTypeOp::ImplicitCoercion, physical, result);
            physical
        };
        // The helper is a Kotlin declaration (`infix fun Int.until(to: Int)`): its parameters are
        // the representation each bound is passed in, as for any selected call.
        if let Some(parameters) = declared_parameters {
            ir.call_declared_params.insert(call, parameters);
        }
    }
    Ok(())
}

/// The static call of a range helper over `start` and `end`, and the parameters it declares.
fn static_call(
    callable: krusty::libraries::LibraryCallable,
    start: ExprId,
    end: ExprId,
) -> (IrExpr, Option<Box<[Ty]>>) {
    let physical_name = callable.physical_name().to_string();
    let call = IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: callable.owner,
            name: physical_name,
            descriptor: callable.descriptor,
            inline: callable.inline,
        }),
        dispatch_receiver: None,
        args: vec![start, end],
    };
    (call, callable.declared_params)
}

fn coerce(ir: &mut IrFile, cause: ExprId, value: ExprId, source: Ty, target: Ty) -> ExprId {
    if source == target {
        return value;
    }
    let value = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, target));
    copy_expression_facts(ir, cause, value);
    value
}

/// Downgrade `SyntheticOriginKind::InlinedCall` on `expression` to a plain FIR origin when an
/// expansion is realized outside in-place IR inlining (for example, bytecode inlining).
fn clear_inlined_call_origin(ir: &mut IrFile, expression: ExprId) {
    if let Some(IrNodeOrigin::Synthetic {
        cause,
        kind: SyntheticOriginKind::InlinedCall,
    }) = ir.fir_origins.get(&expression).copied()
    {
        ir.fir_origins.insert(expression, IrNodeOrigin::Fir(cause));
    }
}

/// Give a part of the realized construction (a coerced bound, a trailing `null`, the physical call
/// under a result coercion) the construction's source facts. Only the construction itself ends an
/// inlined call, so a part takes the cause of that provenance as its own origin.
fn copy_expression_facts(ir: &mut IrFile, source: ExprId, target: ExprId) {
    if let Some(origin) = ir.fir_origins.get(&source).copied() {
        let origin = match origin {
            IrNodeOrigin::Synthetic {
                cause,
                kind: SyntheticOriginKind::InlinedCall,
            } => IrNodeOrigin::Fir(cause),
            origin => origin,
        };
        ir.fir_origins.insert(target, origin);
    }
    if let Some(line) = ir.statement_line(source) {
        ir.set_statement_line(target, line);
    }
    ir.copy_position(source, target);
}

/// The JVM's counted loops: Java-like counter loops HotSpot recognizes, with the calls kotlinc
/// inlines into an unsigned loop's header realized as inlined, as its line rules need.
pub const COUNTED_LOOPS: krusty::backend::counted_loops::CountedLoopPolicy =
    krusty::backend::counted_loops::CountedLoopPolicy {
        style: krusty::backend::counted_loops::CounterLoopStyle::JavaLike,
        inlining: krusty::backend::counted_loops::HeaderInlining::Kotlinc,
        until_steps: krusty::backend::counted_loops::UntilSteps::Built,
    };
