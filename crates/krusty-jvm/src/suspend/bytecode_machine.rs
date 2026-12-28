//! The suspend functions whose state machine kotlinc's coroutine transformer builds from their
//! finished bytecode, as kotlinc does.
//!
//! Such a function keeps its body. It only takes the CPS signature: each suspension point passes
//! the function's own `$completion` on, and the returns box to `Object`. The emitter marks every
//! suspension point the way kotlinc's codegen does, and the transformer builds the machine when the
//! class is written. This pass creates the continuation class with the fields every machine has;
//! the spill fields and `@DebugMetadata` come from the transformer.
//!
//! The functions taken so far are top-level functions and class members whose suspension points
//! are all plain calls and which call no inline function; a call to a member, on any receiver, is
//! as plain as a call to a top-level function. An overridable member's machine is built in the
//! `$suspendImpl` its body moves to (`jvm::suspend_impls`). Suspend lambdas of that shape go through
//! `suspend_lambda`, which shares the eligibility and suspension collection here. An interface
//! default whose own suspension points include a `super` call is taken the same way: the machine
//! lives in its `$suspendImpl` and the super call is `invokespecial`. A suspension in the literal
//! lambda of a reified classpath inline callee, or of a classpath inline suspend callee spliced
//! from its `$$forInline` copy, is taken as a point of this frame once the method inliner places
//! the lambda. Other interface bodies, and other spliced inline bodies, keep the IR machine.

pub(super) mod spliced_lambdas;

use krusty::fx_hash::HashSet;

use super::cps::{
    frame_suspensions, placed_lambda_suspensions, spliced_inline_suspensions,
    spliced_suspension_lambda_impls, TransformedMachine, TransformedSuspension,
};
use super::cps_returns::{ensure_fallthrough_return, return_tail_calls};
use super::emission_facts::{ContinuationEnclosingMethod, ContinuationMetadata, MachineOutputs};
use super::spill_layout::{suspension_points_in_order, SpillLayout};
use super::{
    adopt_cps_signature, append_continuation, box_returns, build_continuation_class,
    realize_coroutine_context, recorded_suspension_result, shift_locals, suspend_call_fid,
    EmitTimeMachines, MachineContext,
};
use crate::local_class_names::name_continuation;
use krusty::ir::{for_each_child, Callee, ExprId, IrExpr, IrFile};
use krusty::types::Ty;

/// What a routed function needs from the rest of the pass.
pub(super) struct Route<'a, 'b, 'o> {
    pub(super) facade: &'a str,
    pub(super) suspend_set: &'a HashSet<u32>,
    pub(super) context: &'a MachineContext<'a>,
    pub(super) machines: &'b mut EmitTimeMachines,
    pub(super) outputs: &'b mut MachineOutputs<'o>,
}

/// What the transformer is asked to take: a named function, whose continuation is a class of its
/// own, or a suspend lambda's body, whose class is the continuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    NamedFunction,
    SuspendLambda,
}

/// Whether the transformer takes `fid`.
pub(super) enum Routed {
    Taken,
    NotEligible,
    /// Taken, but a call could not be given its continuation: the file cannot be compiled.
    Failed,
}

/// Route `fid`, whose body is `body`, to the transformer when it is one of the shapes it takes.
pub(super) fn route(
    ir: &mut IrFile,
    fid: u32,
    body: ExprId,
    mut route: Route<'_, '_, '_>,
) -> Routed {
    if eligible_points(ir, fid, body, &route, Subject::NamedFunction).is_none() {
        return Routed::NotEligible;
    }
    let Some(suspensions) = owned_suspensions(ir, fid, body, &mut route, Subject::NamedFunction)
    else {
        return Routed::Failed;
    };
    let function = &ir.functions[fid as usize];
    let name = function.name.clone();
    let declared_params = super::physical_parameters(ir, fid, &function.params);
    let unit_return = route.context.orig_rets[fid as usize] == Ty::Unit;

    let reads = located_continuation_reads(ir, body, true);
    let fake_continuations: Vec<ExprId> = reads.iter().map(|&(read, _)| read).collect();
    let block_continuations: Vec<ExprId> = reads
        .iter()
        .filter(|&&(_, inside)| inside)
        .map(|&(read, _)| read)
        .collect();
    let completion = adopt_cps_signature(ir, fid);
    shift_locals(ir, body, completion);
    // `coroutineContext` is the context of the continuation kotlinc's transformer puts in place
    // of the fake one: the machine's own, or `$completion` when there is no suspension point.
    realize_coroutine_context(ir, body, IrExpr::CurrentContinuation);
    // A `suspendCoroutineUninterceptedOrReturn` block is given the continuation already: it reads
    // it as a fake one.
    let calls = suspensions
        .iter()
        .filter(|suspension| !ir.is_unintercepted_suspension(suspension.call))
        .collect::<Vec<_>>();
    let bound = super::function_continuation_bindings::bound_continuation_slots(
        ir,
        body,
        &calls
            .iter()
            .map(|suspension| suspension.call)
            .collect::<Vec<_>>(),
    );
    for suspension in calls {
        let continuation = match bound.get(&suspension.call) {
            Some(&slot) => ir.add_expr(IrExpr::GetValue(slot)),
            None => ir.add_expr(IrExpr::CurrentContinuation),
        };
        // A generated call that enters its line only where its operands begin (a reference
        // carrier's `invoke`) enters it at the continuation it now reads too.
        if let Some(line) = ir.dispatch_line(suspension.call) {
            ir.set_source_line(continuation, line);
        }
        if !append_continuation(
            ir,
            suspension.call,
            continuation,
            route.outputs.default_call_operands,
        ) {
            return Routed::Failed;
        }
    }
    // The line kotlinc marks a suspend function's tail returns at, by function shape. A block body
    // falls off its closing brace, which the function records. An expression body has no brace:
    // the return lowering appends after its expression carries the expression's end line.
    let tail_return_line = match ir.function_position(fid).close_line {
        Some(close) => Some(close),
        None => match ir.expr(body) {
            IrExpr::Block { stmts, .. } => stmts
                .last()
                .and_then(|&last| ir.implicit_return_end_line(last)),
            _ => None,
        },
    };
    let own_result = route.context.orig_rets[fid as usize];
    let tail_calls: Vec<ExprId> = suspensions
        .iter()
        .filter(|suspension| {
            unit_return
                || suspension.result == own_result
                // A generic result is the erased `Object` kotlinc returns as it is for a declared
                // reference result; the function's own cast is the consumer's, not the tail's.
                || (suspension.result.is_ty_param()
                    && matches!(
                        own_result.non_null().kind(),
                        krusty::types::TyKind::Obj(classifier, _)
                            if !ir.is_value_class_name(classifier)
                    ))
        })
        .map(|suspension| suspension.call)
        .collect();
    return_tail_calls(ir, body, &tail_calls, unit_return, tail_return_line);
    if !box_returns(ir, body) {
        return Routed::Failed;
    }
    // kotlinc maps a `Unit` function's implicit return to the body's closing `}`.
    ensure_fallthrough_return(ir, fid, body, unit_return, route.suspend_set);

    // A function only ever inlined is never called: no continuation class re-enters it, so
    // leave continuation naming and declaration paths unset.
    if crate::suspend_inline_functions::keeps_marked_body(ir, fid) {
        route.machines.record_transformed(
            fid,
            TransformedMachine {
                continuation_class: String::new(),
                suspensions,
                lambda: None,
                fake_continuations,
                block_continuations,
            },
        );
        return Routed::Taken;
    }

    // A member's continuation nests under its class, a top-level function's under the facade.
    let semantic_owner = ir.functions[fid as usize].dispatch_receiver;
    let (receiver, static_owner) = super::continuation_class::reentry_owners(ir, fid);
    let class_owner = semantic_owner.or(static_owner);
    let owner = class_owner.map_or_else(|| route.facade.to_string(), |owner| owner.render());
    let continuation_class = name_continuation(ir, fid, &owner, class_owner, route.facade);
    let machine = |suspensions| TransformedMachine {
        continuation_class: continuation_class.clone(),
        suspensions,
        lambda: None,
        fake_continuations: fake_continuations.clone(),
        block_continuations: block_continuations.clone(),
    };
    if build_continuation_class(
        ir,
        &continuation_class,
        &SpillLayout::default(),
        route.outputs.suspended_result_returns,
        super::continuation_class::ContinuationOwner {
            function: fid,
            receiver,
            static_owner,
            params: &declared_params,
        },
    )
    .is_none()
    {
        return Routed::Failed;
    }
    // The continuation belongs to the method that carries the machine, `$completion` included: an
    // overridable member's is the `$suspendImpl` its body moves to, which takes the receiver first.
    let function = &ir.functions[fid as usize];
    let cps_params = super::physical_parameters(ir, fid, &function.params);
    let (method, method_params, enclosing_method) =
        match receiver.filter(|_| crate::suspend_impls::moves_to_suspend_impl(ir, fid)) {
            Some(owner) => {
                let impl_name = crate::suspend_impls::suspend_impl_name(&name);
                (
                    impl_name.clone(),
                    std::iter::once(Ty::obj_name(owner))
                        .chain(cps_params)
                        .collect(),
                    ContinuationEnclosingMethod::Named(impl_name),
                )
            }
            None => (name, cps_params, ContinuationEnclosingMethod::Function(fid)),
        };
    // The arrays the transformer computes replace these when the continuation class is written.
    route.outputs.continuation_metadata.insert(
        krusty::types::type_name(&continuation_class),
        ContinuationMetadata {
            m: method,
            c: owner.replace('/', "."),
            v: 2,
            enclosing_class: owner,
            enclosing_method,
            enclosing_descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                &method_params,
                &function.ret,
            ),
            ..ContinuationMetadata::default()
        },
    );
    route.machines.record_transformed(fid, machine(suspensions));
    Routed::Taken
}

/// Give `body`, which the transformer takes, one node per use, and its suspension points in order
/// with each callee's declared result. `None` when a call could not be given its own copy.
pub(super) fn owned_suspensions(
    ir: &mut IrFile,
    fid: u32,
    body: ExprId,
    route: &mut Route<'_, '_, '_>,
    subject: Subject,
) -> Option<Vec<TransformedSuspension>> {
    // Common IR is a DAG: the CPS rewrites change nodes in place, so this body first owns one node
    // per use, as it does on the IR machine's path.
    for (source, target) in krusty::ir::make_expression_children_unique_tracked(ir, body) {
        let (IrExpr::Call { args, .. } | IrExpr::New { args, .. }) = &ir.exprs[target as usize]
        else {
            continue;
        };
        if !route
            .outputs
            .default_call_operands
            .clone_call(source, target, args)
        {
            return None;
        }
    }
    let points = eligible_points(ir, fid, body, route, subject)?;
    // A lambda the method inliner places, whose body suspends, has no standalone `invoke` to emit:
    // that method would have no continuation to pass on, and every call to the lambda is placed.
    for implementation in spliced_suspension_lambda_impls(ir, body, route.suspend_set) {
        ir.inline_only_fns.insert(implementation);
    }
    Some(
        points
            .iter()
            .map(|&call| {
                let resumed_box =
                    super::value_class_results::resumed_box(ir, call, route.suspend_set);
                // A call that returns a value class's carrier where it does not suspend is that
                // carrier on either path once the resumed box is unboxed.
                let result = match (resumed_box, suspend_call_fid(ir, call, route.suspend_set)) {
                    (Some((_, carrier)), _) => carrier,
                    (None, Some(callee)) => route.context.orig_rets[callee as usize],
                    (None, None) => recorded_suspension_result(ir, call)
                        .expect("an eligible suspension point records its result"),
                };
                TransformedSuspension {
                    call,
                    result,
                    resumed_box,
                }
            })
            .collect(),
    )
}

/// The suspension points of `fid` in order, when the transformer takes it as `subject`.
pub(super) fn eligible_points(
    ir: &IrFile,
    fid: u32,
    body: ExprId,
    route: &Route<'_, '_, '_>,
    subject: Subject,
) -> Option<Vec<ExprId>> {
    let function = &ir.functions[fid as usize];
    let top_level = function.is_static && function.dispatch_receiver.is_none();
    let suspend_set = route.suspend_set;
    // A suspension in a lambda the method inliner places for a reified classpath callee, or for an
    // inline suspend callee spliced from its `$$forInline` copy, is one of this method's points once
    // the lambda is inlined, in the order the frame runs them; any other spliced suspension declines
    // below.
    let placed = placed_lambda_suspensions(ir, body, suspend_set);
    let points = match &placed {
        Some(placed) if !placed.is_empty() => {
            let own = suspension_points_in_order(ir, body, suspend_set);
            frame_suspensions(ir, body, suspend_set)
                .into_iter()
                .filter(|point| own.contains(point) || placed.contains(point))
                .collect()
        }
        _ => suspension_points_in_order(ir, body, suspend_set),
    };
    // A class member: its machine stays in the member, or, for an overridable one, moves with its
    // body to `$suspendImpl`. An interface default is the same machine when one of its own
    // suspension points is a `super` call; the IR machine declines that invokespecial.
    let super_suspension = points.iter().any(|&call| {
        matches!(
            &ir.exprs[call as usize],
            IrExpr::Call {
                callee: call_callee,
                ..
            } if matches!(&**call_callee, Callee::Special { .. })
        )
    });
    let class_member = !function.is_static
        && function.dispatch_receiver.is_some_and(|owner| {
            ir.classes.iter().any(|class| {
                class.fq_name_id() == owner && (!class.is_interface || super_suspension)
            })
        });
    // Shapes the transformer cannot take at all: a suspension spliced in from an inline body, or
    // a read of the function's own continuation other than a named function's
    // `suspendCoroutineUninterceptedOrReturn` block, which kotlinc realizes through a fake one.
    let body_declines: [(&dyn Fn() -> bool, &str); 2] = [
        (
            &|| placed.is_none() && !spliced_inline_suspensions(ir, body, suspend_set).is_empty(),
            "suspends in a spliced inline body",
        ),
        (
            &|| match subject {
                Subject::NamedFunction => reads_continuation_outside_fake_reads(ir, body, true),
                Subject::SuspendLambda => reads_continuation_outside_fake_reads(ir, body, false),
            },
            "reads its own continuation",
        ),
    ];
    // Gates of the state machine itself: its spills, its continuation class and that class's
    // `@DebugMetadata`. A named function with no suspension point has none of them, as kotlinc's
    // transformer returns before building them; a suspend lambda's `invokeSuspend` always has its
    // machine.
    let machine_declines: [(&dyn Fn() -> bool, &str); 4] = [
        (
            &|| !route.context.null_out_dead_spills,
            "no spill clean-up in the runtime",
        ),
        (
            &|| subject == Subject::NamedFunction && !(top_level || class_member),
            "not top-level or a class member",
        ),
        (
            &|| ir.function_position(fid).decl_line.is_none(),
            "no declaration line",
        ),
        (
            &|| ir.jvm_suspend_impl_bodies.contains_key(&fid),
            "an interface body",
        ),
    ];
    // A function only ever inlined keeps its marked body and gets no machine at all.
    let machineless =
        points.is_empty() || crate::suspend_inline_functions::keeps_marked_body(ir, fid);
    let machine_declines: &[(&dyn Fn() -> bool, &str)] =
        if machineless && subject == Subject::NamedFunction {
            &[]
        } else {
            &machine_declines
        };
    // Checked in order, each only while every earlier one holds.
    let declined = body_declines
        .iter()
        .chain(machine_declines)
        .find_map(|(declines, reason)| declines().then_some(*reason));
    if let Some(reason) = declined {
        krusty::trace_compiler!(
            "suspend",
            "transformer declines {}: {reason}",
            function.name
        );
        return None;
    }
    let plain_call = |call: ExprId| {
        // A suspend function value is `InvokeFunction`: the continuation is appended and the
        // invoke is marked like any other suspension the transformer takes.
        let direct = matches!(
            ir.exprs[call as usize],
            IrExpr::Call { .. } | IrExpr::MethodCall { .. } | IrExpr::InvokeFunction { .. }
        );
        let block = ir.is_unintercepted_suspension(call) && subject == Subject::NamedFunction;
        (direct && !ir.intrinsic_suspension_points.contains_key(&call) || block)
            && (suspend_call_fid(ir, call, route.suspend_set).is_some()
                || recorded_suspension_result(ir, call).is_some())
    };
    if !points.iter().all(|&call| plain_call(call)) {
        krusty::trace_compiler!(
            "suspend",
            "transformer declines {}: a suspension point is not a plain call",
            function.name
        );
        return None;
    }
    Some(points)
}

/// Whether `declaration` binds an inline suspend lambda's continuation operand to its
/// `$completion`. kotlinc's inliner finds the fake continuation there, and its transformer puts the
/// real one in its place.
fn binds_inline_continuation_operand(ir: &IrFile, declaration: ExprId) -> bool {
    (ir.invocation_operand_bindings.contains(&declaration)
        || matches!(
            ir.debug_local_provenance(declaration),
            Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { depth: 1.. })
        ))
        && matches!(
            ir.exprs[declaration as usize],
            IrExpr::Variable { init: Some(init), .. }
                if matches!(ir.exprs[init as usize], IrExpr::CurrentContinuation)
        )
}

/// Whether the body reads its own continuation where kotlinc has no fake one in its place: outside
/// a `suspendCoroutineUninterceptedOrReturn` block and an inline suspend lambda's operands. The
/// body of a suspend lambda an inline call places in an object is that object's method's.
fn reads_continuation_outside_fake_reads(ir: &IrFile, expression: ExprId, blocks: bool) -> bool {
    if blocks && ir.is_unintercepted_suspension(expression)
        || binds_inline_continuation_operand(ir, expression)
    {
        return false;
    }
    if let IrExpr::Lambda { captures, .. } = &ir.exprs[expression as usize] {
        if spliced_lambdas::placed_in_an_object(ir, expression) {
            return captures
                .iter()
                .any(|&capture| reads_continuation_outside_fake_reads(ir, capture, blocks));
        }
    }
    if let IrExpr::CurrentContinuation = ir.exprs[expression as usize] {
        return true;
    }
    let mut found = false;
    for_each_child(&ir.exprs, expression, &mut |child| {
        found = found || reads_continuation_outside_fake_reads(ir, child, blocks);
    });
    found
}

/// The continuation reads kotlinc realizes through a fake continuation: those inside the body's
/// `suspendCoroutineUninterceptedOrReturn` blocks (`blocks`) and its inline suspend lambdas'
/// continuation operands.
pub(super) fn fake_continuation_reads(ir: &IrFile, body: ExprId, blocks: bool) -> Vec<ExprId> {
    located_continuation_reads(ir, body, blocks)
        .into_iter()
        .map(|(read, _)| read)
        .collect()
}

/// [`fake_continuation_reads`], each paired with whether a `suspendCoroutineUninterceptedOrReturn`
/// block holds it.
fn located_continuation_reads(ir: &IrFile, body: ExprId, blocks: bool) -> Vec<(ExprId, bool)> {
    fn collect(
        ir: &IrFile,
        expression: ExprId,
        inside: bool,
        blocks: bool,
        reads: &mut Vec<(ExprId, bool)>,
    ) {
        let inside = inside || blocks && ir.is_unintercepted_suspension(expression);
        if inside && matches!(ir.exprs[expression as usize], IrExpr::CurrentContinuation) {
            reads.push((expression, inside));
        }
        if binds_inline_continuation_operand(ir, expression) {
            if let IrExpr::Variable {
                init: Some(init), ..
            } = ir.exprs[expression as usize]
            {
                reads.push((init, inside));
            }
            return;
        }
        for_each_child(&ir.exprs, expression, &mut |child| {
            collect(ir, child, inside, blocks, reads)
        });
    }
    let mut reads = Vec::new();
    collect(ir, body, false, blocks, &mut reads);
    reads
}
