use super::*;
use krusty::ir::{Callee, IrClass, IrFunction, SameModuleInlining};
use krusty::types::InlineParameterModifier;

#[test]
fn inline_arguments_follow_each_recorded_call_kind_and_modifier() {
    let mut ir = IrFile::default();
    ir.set_same_module_inlining(SameModuleInlining::CompiledBodies);
    let function_type = Ty::fun(vec![], Ty::Unit);
    let add_callee = |ir: &mut IrFile, name: &str, arity: usize| {
        ir.add_fun(IrFunction {
            name: name.into(),
            params: vec![function_type; arity],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None; arity],
        })
    };
    let static_callee = add_callee(&mut ir, "apply", 1);
    let method_callee = add_callee(&mut ir, "accept", 2);
    let mut owner = IrClass::synthetic(krusty::types::type_name("CallbackOwner"));
    owner.methods.push(method_callee);
    let class = ir.add_class(owner);
    let classpath = ir.add_expr(IrExpr::UnitInstance);
    let same_module = ir.add_expr(IrExpr::UnitInstance);
    let compiled = ir.add_expr(IrExpr::UnitInstance);
    let noinline = ir.add_expr(IrExpr::UnitInstance);
    let ordinary = ir.add_expr(IrExpr::UnitInstance);
    for (argument, classpath_site) in [(classpath, true), (same_module, false), (ordinary, false)] {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(static_callee)),
            dispatch_receiver: None,
            args: vec![argument],
        });
        if classpath_site {
            ir.inline_call_sites.insert(call);
        } else if argument == same_module {
            ir.module_inline_calls.insert(call);
        }
    }
    let overlapping = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(static_callee)),
        dispatch_receiver: None,
        args: vec![ordinary],
    });
    ir.inline_call_sites.insert(overlapping);
    ir.record_compiled_inline_call(overlapping, static_callee);

    let call = ir.add_expr(IrExpr::MethodCall {
        class,
        index: 0,
        receiver: ordinary,
        args: vec![Some(compiled), Some(noinline)],
        type_arguments: Box::default(),
    });
    ir.record_compiled_inline_call(call, method_callee);
    ir.call_declared_params
        .insert(call, vec![function_type; 2].into());
    ir.call_inline_modifiers.insert(
        call,
        vec![
            InlineParameterModifier::Crossinline,
            InlineParameterModifier::Noinline,
        ]
        .into(),
    );

    for argument in [classpath, same_module, compiled] {
        assert!(inline_call_argument(&ir, argument));
    }
    for argument in [noinline, ordinary] {
        assert!(!inline_call_argument(&ir, argument));
    }
}
