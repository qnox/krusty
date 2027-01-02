//! A C call that passes a `CValuesRef` which is not a `CPointer`.
//!
//! Kotlin/Native lowers such an argument as `ref?.getPointer(memScope)`, with a memory scope that
//! lives for the call and is cleared right after it (`array.refTo(0)` pins the array in that scope
//! for exactly that long). The call stays an ordinary dependency call through checking. A target
//! that asks for this ([`krusty::backend::CommonIrPreparation::target_calls`]) rewrites each
//! emitted call of a direct C function with a `CValuesRef` parameter into
//!
//! ```text
//! { val scope = MemScope(); try { f(.., ref?.getPointer(scope), ..) } finally { scope.clearImpl() } }
//! ```
//!
//! built from the stdlib's own `MemScope`, `getPointer` and `clearImpl`, so the dependency
//! inventory roots them like any other call and the lowering only passes the pointer's address.

use krusty::backend::target_calls::{MemoryScopeBridge, TargetCallFacts};
use krusty::ir::{Callee, ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrTypeOp, IrWhenOrigin};
use krusty::types::Ty;

fn is_values_ref(ty: Ty) -> bool {
    ty.non_null()
        .nominal_classifier()
        .is_some_and(|class| class.matches("kotlinx/cinterop/CValuesRef"))
}

/// Whether `argument` already is the address a C call passes: `null`, or a `CPointer` the
/// program declares. The checker upcasts an argument to the parameter's type, so the upcast is
/// looked through down to the first node checked as a `CPointer`.
fn passes_as_address(ir: &IrFile, argument: ExprId) -> bool {
    let mut argument = argument;
    loop {
        if ir
            .checked_type(argument)
            .and_then(|ty| ty.non_null().nominal_classifier())
            .is_some_and(|class| class.matches("kotlinx/cinterop/CPointer"))
        {
            return true;
        }
        match ir.expr(argument) {
            IrExpr::Const(IrConst::Null) => return true,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => argument = *arg,
            _ => return false,
        }
    }
}

fn typed(ir: &mut IrFile, expression: IrExpr, ty: Ty) -> ExprId {
    let id = ir.add_expr(expression);
    ir.set_logical_type(id, ty);
    id
}

pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    let Some(bridge) = facts.memory_scope else {
        return Ok(());
    };
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut calls = Vec::new();
    for root in roots {
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call {
                callee,
                dispatch_receiver: None,
                args,
            } = ir.expr(expression)
            else {
                continue;
            };
            let Callee::External {
                target,
                params,
                ret,
                defaults,
                ..
            } = &**callee
            else {
                continue;
            };
            if !defaults.is_empty() || !facts.values_ref_targets.contains(target) {
                continue;
            }
            let scoped: Vec<(ExprId, Ty)> = args
                .iter()
                .zip(params)
                .filter(|(argument, parameter)| {
                    is_values_ref(**parameter) && !passes_as_address(ir, **argument)
                })
                .map(|(argument, parameter)| (*argument, *parameter))
                .collect();
            if !scoped.is_empty() {
                calls.push((expression, *ret, scoped));
            }
        }
    }
    for (expression, ret, scoped) in calls {
        rewrite(ir, bridge, expression, ret, &scoped);
    }
    Ok(())
}

fn rewrite(
    ir: &mut IrFile,
    bridge: &MemoryScopeBridge,
    expression: ExprId,
    ret: Ty,
    scoped: &[(ExprId, Ty)],
) {
    let scope_ty = Ty::obj_name(bridge.scope.classifier);
    let slot = ir.next_value_slot();
    let construction = typed(
        ir,
        IrExpr::New {
            internal: bridge.scope.classifier,
            args: Vec::new(),
            ctor_params: Some(Vec::new()),
            declared_params: Some(Box::new([])),
            ctor_desc: None,
            external_target: Some(bridge.scope.constructor),
            defaults: Box::new([]),
            default_prefix_count: 0,
        },
        scope_ty,
    );
    let open = typed(
        ir,
        IrExpr::Variable {
            index: slot,
            ty: scope_ty,
            init: Some(construction),
            named: false,
        },
        Ty::Unit,
    );

    let mut pointers = krusty::fx_hash::HashMap::default();
    for (argument, parameter) in scoped {
        let element = parameter.non_null().type_args()[0];
        let pointer = Ty::obj_args("kotlinx/cinterop/CPointer", &[element]);
        let reference = typed(
            ir,
            IrExpr::Variable {
                index: ir.next_value_slot(),
                ty: *parameter,
                init: Some(*argument),
                named: false,
            },
            Ty::Unit,
        );
        let IrExpr::Variable { index: held, .. } = *ir.expr(reference) else {
            unreachable!("built as a variable above");
        };
        // `reference?.getPointer(scope)`: a null reference crosses as a null pointer.
        let null_read = typed(ir, IrExpr::GetValue(held), *parameter);
        let null = typed(ir, IrExpr::Const(IrConst::Null), Ty::nullable(Ty::Nothing));
        let is_null = typed(
            ir,
            IrExpr::primitive_bin_op(IrBinOp::Eq, null_read, null),
            Ty::Boolean,
        );
        let none = typed(ir, IrExpr::Const(IrConst::Null), Ty::nullable(Ty::Nothing));
        let receiver = typed(ir, IrExpr::GetValue(held), parameter.non_null());
        let scope = typed(ir, IrExpr::GetValue(slot), scope_ty);
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target: bridge.pointer_of,
                default_provider: None,
                params: vec![bridge.pointer_scope],
                ret: pointer,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: Some(receiver),
            args: vec![scope],
        });
        ir.set_logical_type(call, pointer);
        ir.call_declared_ret.insert(call, pointer);
        ir.member_dispatch.classes.insert(
            call,
            parameter
                .non_null()
                .nominal_classifier()
                .expect("a CValuesRef parameter names its class"),
        );
        // A `CPointer` answers `getPointer` with itself. It is a value class: the reference
        // holds its box, which the type test finds and the cast unwraps, so it is never asked to
        // dispatch.
        let star = Ty::obj_args(
            "kotlinx/cinterop/CPointer",
            &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
        );
        let tested = typed(ir, IrExpr::GetValue(held), parameter.non_null());
        let is_pointer = typed(
            ir,
            IrExpr::type_op(IrTypeOp::InstanceOf, tested, star),
            Ty::Boolean,
        );
        let boxed = typed(ir, IrExpr::GetValue(held), parameter.non_null());
        let unwrapped = typed(ir, IrExpr::type_op(IrTypeOp::Cast, boxed, pointer), pointer);
        let nullable = Ty::nullable(pointer);
        let guarded = typed(
            ir,
            IrExpr::When {
                branches: vec![
                    (Some(is_null), none),
                    (Some(is_pointer), unwrapped),
                    (None, call),
                ],
                origin: IrWhenOrigin::Synthesized,
            },
            nullable,
        );
        ir.whens.exhaustive.insert(guarded, nullable);
        let block = typed(
            ir,
            IrExpr::Block {
                stmts: vec![reference],
                value: Some(guarded),
            },
            nullable,
        );
        pointers.insert(*argument, block);
    }
    let call = krusty::ir::clone::relocate_with_operands(ir, expression, |operand| {
        pointers.get(&operand).copied().unwrap_or(operand)
    });

    let scope = typed(ir, IrExpr::GetValue(slot), scope_ty);
    let clear = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: bridge.clear,
            default_provider: None,
            params: Vec::new(),
            ret: Ty::Unit,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(scope),
        args: Vec::new(),
    });
    ir.set_logical_type(clear, Ty::Unit);
    ir.call_declared_ret.insert(clear, Ty::Unit);
    ir.member_dispatch
        .classes
        .insert(clear, bridge.scope.classifier);
    // The scope is cleared however the call ends: a `getPointer` or a later argument that throws
    // still releases what the scope pinned or allocated.
    let guarded = typed(
        ir,
        IrExpr::Try {
            body: call,
            catches: Vec::new(),
            finally: Some(clear),
            result: ret,
        },
        ret,
    );
    let (stmts, value) = if ret == Ty::Unit {
        (vec![open, guarded], None)
    } else {
        (vec![open], Some(guarded))
    };
    ir.exprs[expression as usize] = IrExpr::Block { stmts, value };
    ir.set_logical_type(expression, ret);
}
