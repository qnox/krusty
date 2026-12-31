//! A call of an inline function in a dependency body is expanded from the function's lowered
//! body, as kotlinc expands it when it links a library compiled before Kotlin 2.4.20.

use super::demo_package::{
    demo_file_private_inlining, demo_inlining, demo_suspend_inlining, eqeq, operator, Body, Demo, T,
};
use super::{base, local_symbol, validated, DependencyBodyUnit};
use crate::ir::{Callee, FunId, IrConst, IrExpr, IrFile};
use crate::metadata::klib_ir::tree::{
    KlibIrBody, KlibIrExprId, KlibIrExprKind, KlibIrFileEntry, KlibIrFunction, KlibIrStatement,
    KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrSymbol, KlibIrSymbolKind};

/// The functions of `ir` whose body calls `callee`.
fn callers(ir: &IrFile, callee: FunId) -> Vec<FunId> {
    let mut found = Vec::new();
    for (function, declaration) in ir.functions.iter().enumerate() {
        let Some(body) = declaration.body else {
            continue;
        };
        let mut pending = vec![body];
        while let Some(expression) = pending.pop() {
            if let IrExpr::Call { callee: called, .. } = ir.expr(expression) {
                if matches!(&**called, Callee::Local { function: target, .. } if *target == callee)
                {
                    found.push(function as FunId);
                    break;
                }
            }
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
    }
    found
}

fn function_named(ir: &IrFile, name: &str) -> FunId {
    let matching = ir
        .functions
        .iter()
        .enumerate()
        .filter(|(_, function)| function.name == name)
        .map(|(id, _)| id as FunId)
        .collect::<Vec<_>>();
    let [function] = matching[..] else {
        panic!("one function `{name}` in {matching:?}")
    };
    function
}

/// The labels of the loops `function`'s body declares.
fn loop_labels(ir: &IrFile, function: FunId) -> Vec<String> {
    let mut labels = Vec::new();
    let mut pending = vec![ir.functions[function as usize]
        .body
        .expect("a lowered body")];
    while let Some(expression) = pending.pop() {
        if let IrExpr::While {
            label: Some(label), ..
        } = ir.expr(expression)
        {
            labels.push(label.clone());
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    labels
}

fn sole_return(body: &mut Body) -> Option<Vec<KlibIrStatement>> {
    let value = body.param(0);
    Some(vec![body.ret(value)])
}

#[test]
fn a_call_of_an_inline_function_is_expanded_from_its_lowered_body() {
    let demo = demo_inlining(
        &[("same", &[T::Int], T::Int), ("caller", &[T::Int], T::Int)],
        &["same"],
        |name, body| match name {
            "same" => sole_return(body),
            _ => {
                let argument = body.param(0);
                let call = body.call("same", vec![argument], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "same"])
        .expect("the inline call expands");
    let ir = unit.ir();
    validated(ir);
    let same = function_named(ir, "same");
    let caller = function_named(ir, "caller");
    assert!(ir.inline_only_fns.contains(&same));
    assert!(!ir.inline_only_fns.contains(&caller));
    // The function's own body still makes no call, and no emitted body calls it.
    assert_eq!(callers(ir, same), Vec::<FunId>::new());
    // A sole tail return is the expansion's value: no frame loop is left behind.
    assert_eq!(loop_labels(ir, caller), Vec::<String>::new());
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![caller],
        "an inline function is not exported"
    );
}

#[test]
fn an_inline_body_returning_early_leaves_through_its_expansion_frame() {
    let demo = demo_inlining(
        &[
            ("choose", &[T::Boolean], T::Int),
            ("caller", &[T::Boolean], T::Int),
        ],
        &["choose"],
        |name, body| match name {
            "choose" => {
                let condition = body.param(0);
                let one = body.int(1);
                let early = body.return_(one);
                let conditional = body.branches("IF", vec![(condition, early)], T::Unit);
                let two = body.int(2);
                Some(vec![
                    KlibIrStatement::Expression(conditional),
                    body.ret(two),
                ])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call("choose", vec![argument], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "choose"])
        .expect("the inline call expands");
    let ir = unit.ir();
    validated(ir);
    let choose = function_named(ir, "choose");
    let caller = function_named(ir, "caller");
    assert_eq!(callers(ir, choose), Vec::<FunId>::new());
    let labels = loop_labels(ir, caller);
    let [label] = labels.as_slice() else {
        panic!("one expansion frame: {labels:?}")
    };
    assert!(label.starts_with("$klib_inline$"), "{label}");
    // Both returns store the frame's result before leaving it.
    let stored = ir
        .exprs
        .iter()
        .filter(|expression| matches!(expression, IrExpr::SetValue { .. }))
        .count();
    assert_eq!(stored, 2);
    assert!(ir
        .exprs
        .iter()
        .any(|expression| matches!(expression, IrExpr::Const(IrConst::Int(2)))));
}

/// The expressions `function`'s body reaches.
fn reached(ir: &IrFile, function: FunId) -> Vec<&IrExpr> {
    let mut reached = Vec::new();
    let mut pending = vec![ir.functions[function as usize]
        .body
        .expect("a lowered body")];
    while let Some(expression) = pending.pop() {
        reached.push(ir.expr(expression));
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    reached
}

/// A `() -> Int` lambda literal whose body `build` makes, given the lambda's own return target.
fn lambda(
    body: &mut Body,
    build: impl FnOnce(&mut Body, &KlibIrSymbol) -> Vec<KlibIrStatement>,
) -> KlibIrExprId {
    body.next_slot += 1;
    let symbol = local_symbol(KlibIrSymbolKind::Function, body.next_slot);
    let statements = build(body, &symbol);
    let return_type = body.ty(T::Int);
    let function = body.arena.push_function(KlibIrFunction {
        base: base(symbol),
        name: "<anonymous>".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(statements)),
    });
    body.expr(
        T::Function0Int,
        KlibIrExprKind::FunctionExpression {
            function,
            origin: Some("LAMBDA".to_owned()),
        },
    )
}

/// `return@lambda value` of the lambda `target`.
fn lambda_return(body: &mut Body, target: &KlibIrSymbol, value: KlibIrExprId) -> KlibIrExprId {
    body.expr(
        T::Nothing,
        KlibIrExprKind::Return {
            target: target.clone(),
            value,
        },
    )
}

/// `block()` of the parameter `index`, a `() -> Int`.
fn invoke(body: &mut Body, index: usize) -> KlibIrExprId {
    let block = body.param(index);
    let invoke = operator(&["kotlin"], Some("Function0"), "invoke", &[]);
    body.call_signature(invoke.0, vec![block], None, T::Int)
}

/// No lambda is created and no function value is invoked where `function` runs.
fn assert_no_function_value(ir: &IrFile, function: FunId) {
    let values = reached(ir, function)
        .into_iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Lambda { .. } | IrExpr::InvokeFunction { .. }
            )
        })
        .count();
    assert_eq!(values, 0, "the lambda is expanded, not created");
}

#[test]
fn a_lambda_argument_is_expanded_where_the_inline_body_invokes_it() {
    let demo = demo_inlining(
        &[
            ("run", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run"],
        |name, body| match name {
            "run" => {
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("run", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "run"])
        .expect("the inline call and its lambda expand");
    let ir = unit.ir();
    validated(ir);
    let run = function_named(ir, "run");
    let caller = function_named(ir, "caller");
    assert_eq!(callers(ir, run), Vec::<FunId>::new());
    assert_no_function_value(ir, caller);
    // Both bodies end in a sole tail return, so no frame is left behind.
    assert_eq!(loop_labels(ir, caller), Vec::<String>::new());
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![caller],
        "neither the inline function nor the lambda is exported"
    );
}

/// A `var` the lambda argument captures stays one shared cell where the inline body invokes the
/// lambda: the expansion binds the lambda's cell parameter to the cell itself, never to a copy of
/// the cell's value, so the lambda's reads and writes reach the cell.
#[test]
fn a_captured_var_is_the_cell_the_expanded_lambda_reads_and_writes() {
    let demo = demo_inlining(
        &[
            ("run", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run"],
        |name, body| match name {
            "run" => {
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            _ => {
                let initial = body.int(7);
                let (declaration, symbol) = body.var(T::Int, initial);
                let block = lambda(body, |body, target| {
                    let next = body.int(8);
                    let write = body.set(&symbol, next);
                    let read = body.get(&symbol, T::Int);
                    vec![
                        write,
                        KlibIrStatement::Expression(lambda_return(body, target, read)),
                    ]
                });
                let call = body.call("run", vec![block], T::Int);
                Some(vec![declaration, body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "run"])
        .expect("the inline call and its lambda expand");
    let ir = unit.ir();
    validated(ir);
    let caller = function_named(ir, "caller");
    assert_no_function_value(ir, caller);
    let reached = reached(ir, caller);
    let cells = reached
        .iter()
        .filter(|expression| matches!(expression, IrExpr::RefNew { .. }))
        .count();
    assert_eq!(cells, 1, "the var is one shared cell");
    let copies = reached
        .iter()
        .filter(|expression| {
            matches!(expression, IrExpr::Variable { init: Some(init), .. }
                if matches!(ir.expr(*init), IrExpr::GetValue(_)))
        })
        .count();
    assert_eq!(
        copies, 0,
        "the cell is not copied into a value of its element type"
    );
}

#[test]
fn a_lambda_argument_coerced_to_another_function_type_is_expanded_where_the_inline_body_invokes_it()
{
    let demo = demo_inlining(
        &[
            ("run", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run"],
        |name, body| match name {
            "run" => {
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let block =
                    body.type_operator(KlibIrTypeOperator::ImplicitCast, block, T::Function0Int);
                let call = body.call("run", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "run"])
        .expect("the inline call and its lambda expand");
    let ir = unit.ir();
    validated(ir);
    let run = function_named(ir, "run");
    let caller = function_named(ir, "caller");
    assert_eq!(callers(ir, run), Vec::<FunId>::new());
    assert_no_function_value(ir, caller);
    // Both bodies end in a sole tail return, so no frame is left behind.
    assert_eq!(loop_labels(ir, caller), Vec::<String>::new());
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![caller],
        "neither the inline function nor the lambda is exported"
    );
}

#[test]
fn a_lambda_invoked_twice_is_expanded_at_each_invocation_with_its_own_frame() {
    let demo = demo_inlining(
        &[
            ("twice", &[T::Function0Int], T::Int),
            ("caller", &[T::Boolean], T::Int),
        ],
        &["twice"],
        |name, body| match name {
            "twice" => {
                let first = invoke(body, 0);
                let second = invoke(body, 0);
                Some(vec![KlibIrStatement::Expression(first), body.ret(second)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let condition = body.param(0);
                    let one = body.int(1);
                    let early = lambda_return(body, target, one);
                    let conditional = body.branches("IF", vec![(condition, early)], T::Unit);
                    let two = body.int(2);
                    vec![
                        KlibIrStatement::Expression(conditional),
                        KlibIrStatement::Expression(lambda_return(body, target, two)),
                    ]
                });
                let call = body.call("twice", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "twice"])
        .expect("each invocation expands");
    let ir = unit.ir();
    validated(ir);
    let caller = function_named(ir, "caller");
    assert_no_function_value(ir, caller);
    let labels = loop_labels(ir, caller);
    assert_eq!(labels.len(), 2, "one frame for each invocation: {labels:?}");
    assert!(labels
        .iter()
        .all(|label| label.starts_with("$klib_inline$")));
    assert_ne!(labels[0], labels[1]);
}

#[test]
fn a_lambda_passed_on_to_another_inline_function_is_expanded_there() {
    let demo = demo_inlining(
        &[
            ("run", &[T::Function0Int], T::Int),
            ("outer", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run", "outer"],
        |name, body| match name {
            "run" => {
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            "outer" => {
                let block = body.param(0);
                let call = body.call("run", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("outer", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "outer", "run"])
        .expect("the lambda expands inside the nested expansion");
    let ir = unit.ir();
    validated(ir);
    let caller = function_named(ir, "caller");
    assert_no_function_value(ir, caller);
    assert_eq!(callers(ir, function_named(ir, "run")), Vec::<FunId>::new());
    assert_eq!(
        callers(ir, function_named(ir, "outer")),
        Vec::<FunId>::new()
    );
}

/// `caller` passes a lambda to `outer(crossinline h)`, whose body hands `h` on to the inline
/// `run2(a, b)` and captures it in the lambda it passes as `b`. atomicfu's generated
/// `moveForward` does so: its `handler` goes to `loop` and into the action lambda.
#[test]
fn a_crossinline_lambda_passed_on_and_captured_is_expanded_where_it_is_invoked() {
    let mut demo = demo_inlining(
        &[
            ("run2", &[T::Function0Int, T::Function0Int], T::Int),
            ("outer", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run2", "outer"],
        |name, body| match name {
            "run2" => {
                let second = invoke(body, 1);
                Some(vec![body.ret(second)])
            }
            "outer" => {
                let handler = body.param(0);
                let action = lambda(body, |body, target| {
                    let invocation = invoke(body, 0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, invocation,
                    ))]
                });
                let call = body.call("run2", vec![handler, action], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("outer", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    demo.facts.get_mut("outer").expect("outer").inline_modifiers =
        Box::new([crate::types::InlineParameterModifier::Crossinline]);
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "outer", "run2"])
        .expect("the crossinline lambda expands where each inline body invokes it");
    let ir = unit.ir();
    validated(ir);
    assert_no_function_value(ir, function_named(ir, "caller"));
}

#[test]
fn a_crossinline_lambda_passed_on_through_two_inline_calls_is_expanded_where_it_is_invoked() {
    let mut demo = demo_inlining(
        &[
            ("run2", &[T::Function0Int, T::Function0Int], T::Int),
            ("outer", &[T::Function0Int], T::Int),
            ("middle", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run2", "outer", "middle"],
        |name, body| match name {
            "run2" => {
                let second = invoke(body, 1);
                Some(vec![body.ret(second)])
            }
            "outer" => {
                let handler = body.param(0);
                let action = lambda(body, |body, target| {
                    let invocation = invoke(body, 0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, invocation,
                    ))]
                });
                let call = body.call("run2", vec![handler, action], T::Int);
                Some(vec![body.ret(call)])
            }
            "middle" => {
                let handler = body.param(0);
                let call = body.call("outer", vec![handler], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("middle", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    for name in ["outer", "middle"] {
        demo.facts.get_mut(name).expect(name).inline_modifiers =
            Box::new([crate::types::InlineParameterModifier::Crossinline]);
    }
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "middle", "outer", "run2"])
        .expect("the crossinline lambda expands where each inline body invokes it");
    let ir = unit.ir();
    validated(ir);
    assert_no_function_value(ir, function_named(ir, "caller"));
}

#[test]
fn a_crossinline_lambda_passed_on_to_an_already_expanded_callee_is_expanded_where_it_is_invoked() {
    let mut demo = demo_inlining(
        &[
            ("run2", &[T::Function0Int, T::Function0Int], T::Int),
            ("outer", &[T::Function0Int], T::Int),
            ("middle", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run2", "outer", "middle"],
        |name, body| match name {
            "run2" => {
                let second = invoke(body, 1);
                Some(vec![body.ret(second)])
            }
            "outer" => {
                let handler = body.param(0);
                let action = lambda(body, |body, target| {
                    let invocation = invoke(body, 0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, invocation,
                    ))]
                });
                let call = body.call("run2", vec![handler, action], T::Int);
                Some(vec![body.ret(call)])
            }
            "middle" => {
                let handler = body.param(0);
                let call = body.call("outer", vec![handler], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let first = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let direct = body.call("outer", vec![first], T::Int);
                let call = body.call("middle", vec![block], T::Int);
                Some(vec![KlibIrStatement::Expression(direct), body.ret(call)])
            }
        },
    );
    for name in ["outer", "middle"] {
        demo.facts.get_mut(name).expect(name).inline_modifiers =
            Box::new([crate::types::InlineParameterModifier::Crossinline]);
    }
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "middle", "outer", "run2"])
        .expect("the crossinline lambda expands where each inline body invokes it");
    let ir = unit.ir();
    validated(ir);
    assert_no_function_value(ir, function_named(ir, "caller"));
}

#[test]
fn a_crossinline_lambda_passed_on_into_a_lambda_that_passes_it_on_again_is_expanded_where_it_is_invoked(
) {
    let mut demo = demo_inlining(
        &[
            ("run2", &[T::Function0Int, T::Function0Int], T::Int),
            ("outer", &[T::Function0Int], T::Int),
            ("middle", &[T::Function0Int], T::Int),
            ("again", &[T::Function0Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["run2", "outer", "middle", "again"],
        |name, body| match name {
            "run2" => {
                let second = invoke(body, 1);
                Some(vec![body.ret(second)])
            }
            "outer" => {
                let handler = body.param(0);
                let action = lambda(body, |body, target| {
                    let handler = body.param(0);
                    let invocation = body.call("again", vec![handler], T::Int);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, invocation,
                    ))]
                });
                let call = body.call("run2", vec![handler, action], T::Int);
                Some(vec![body.ret(call)])
            }
            "again" => {
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            "middle" => {
                let handler = body.param(0);
                let call = body.call("outer", vec![handler], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("middle", vec![block], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    for name in ["outer", "middle", "again"] {
        demo.facts.get_mut(name).expect(name).inline_modifiers =
            Box::new([crate::types::InlineParameterModifier::Crossinline]);
    }
    let mut unit = DependencyBodyUnit::default();
    demo.lower(
        &mut unit,
        "caller",
        &["caller", "middle", "outer", "run2", "again"],
    )
    .expect("the crossinline lambda expands where each inline body invokes it");
    let ir = unit.ir();
    validated(ir);
    assert_no_function_value(ir, function_named(ir, "caller"));
}

/// atomicfu's `findSegmentAndMoveForward`: a crossinline handler goes from a loop's condition to a
/// callee that spins on it in a lambda, reading it and returning from the callee out of the lambda.
#[test]
fn a_crossinline_lambda_passed_to_a_callee_that_spins_on_it_is_expanded() {
    let mut demo = demo_inlining(
        &[
            ("spin", &[T::Function0Int, T::Function0Int], T::Boolean),
            ("advance", &[T::Function0Int, T::Int], T::Boolean),
            ("find", &[T::Function0Int, T::Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["spin", "advance", "find"],
        |name, body| match name {
            "spin" => {
                let condition = body.boolean(true);
                let step = invoke(body, 1);
                let step = body.coerced(step);
                let looped = body.block(vec![KlibIrStatement::Expression(step)], T::Unit);
                let spin = body.loop_(1, condition, looped, false);
                let done = body.boolean(false);
                Some(vec![spin, body.ret(done)])
            }
            "advance" => {
                let handler = body.param(0);
                let action = lambda(body, |body, target| {
                    let reached = body.boolean(true);
                    let leave = body.return_(reached);
                    let read = invoke(body, 0);
                    let zero = body.int(0);
                    let guard = body.call_signature(eqeq().0, vec![read, zero], None, T::Boolean);
                    let early = body.branches("IF", vec![(guard, leave)], T::Unit);
                    let invocation = invoke(body, 0);
                    vec![
                        KlibIrStatement::Expression(early),
                        KlibIrStatement::Expression(lambda_return(body, target, invocation)),
                    ]
                });
                let action =
                    body.type_operator(KlibIrTypeOperator::ImplicitCast, action, T::Function0Int);
                let call = body.call("spin", vec![handler, action], T::Boolean);
                Some(vec![body.ret(call)])
            }
            "find" => {
                let handler = body.param(0);
                let step = body.param(1);
                let moved = body.call("advance", vec![handler, step], T::Boolean);
                let found = body.int(7);
                let leave = body.return_(found);
                let guarded = body.branches("IF", vec![(moved, leave)], T::Unit);
                let condition = body.boolean(true);
                let looped = body.block(vec![KlibIrStatement::Expression(guarded)], T::Unit);
                let search = body.loop_(2, condition, looped, false);
                let none = body.int(0);
                Some(vec![search, body.ret(none)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let argument = body.param(0);
                let call = body.call("find", vec![block, argument], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    for name in ["advance", "find"] {
        demo.facts.get_mut(name).expect(name).inline_modifiers = Box::new([
            crate::types::InlineParameterModifier::Crossinline,
            crate::types::InlineParameterModifier::None,
        ]);
    }
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "find", "advance", "spin"])
        .expect("the crossinline lambda expands where each inline body invokes it");
    assert_no_function_value(unit.ir(), function_named(unit.ir(), "caller"));
}

#[test]
fn a_lambda_parameter_the_inline_body_keeps_as_a_value_declines() {
    let demo = demo_inlining(
        &[
            ("keep", &[T::Function0Int], T::Function0Int),
            ("caller", &[T::Int], T::Function0Int),
        ],
        &["keep"],
        |name, body| match name {
            "keep" => {
                let block = body.param(0);
                Some(vec![body.ret(block)])
            }
            _ => {
                let block = lambda(body, |body, target| {
                    let captured = body.param(0);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, captured,
                    ))]
                });
                let call = body.call("keep", vec![block], T::Function0Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    let decline = demo
        .lower(&mut unit, "caller", &["caller", "keep"])
        .expect_err("the lambda would have to be created");
    assert_eq!(
        decline.reason(),
        &crate::klib_lowering::KlibBodyDeclineReason::UnsupportedOperation(
            "an inline function's lambda parameter used other than by invoking it"
        )
    );
}

#[test]
fn a_call_of_a_suspend_inline_function_without_a_prepared_copy_expands_its_serialized_body() {
    let demo = demo_suspend_inlining(
        &[
            ("suspends", &[T::Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["suspends"],
        |name, body| match name {
            "suspends" => sole_return(body),
            _ => {
                let argument = body.param(0);
                let call = body.call("suspends", vec![argument], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "suspends"])
        .expect("the call expands from the serialized body");
    let ir = unit.ir();
    validated(ir);
    let suspends = function_named(ir, "suspends");
    assert!(ir.inline_only_fns.contains(&suspends));
    assert_eq!(ir.suspend_funs, vec![suspends]);
    assert_eq!(callers(ir, suspends), Vec::<FunId>::new());
}

/// kotlinc's `inline fun g(a: Int, b: Int = a): Int = b` and `fun caller(x: Int): Int = g(x)`: the
/// call expands, and the omitted `b` is a local its default initializes from the supplied `a`.
#[test]
fn a_call_of_an_inline_function_leaving_an_argument_to_its_default_is_expanded() {
    let demo = demo_inlining(
        &[
            ("g", &[T::Int, T::Int], T::Int),
            ("caller", &[T::Int], T::Int),
        ],
        &["g"],
        |name, body| match name {
            "g" => {
                let earlier = body.param(0);
                body.default(1, earlier);
                let result = body.param(1);
                Some(vec![body.ret(result)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call_omitting("g", vec![Some(argument), None], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    let caller = demo
        .lower(&mut unit, "caller", &["caller", "g"])
        .expect("the defaulted call expands");
    let ir = unit.ir();
    validated(ir);
    let g = function_named(ir, "g");
    assert!(ir.inline_only_fns.contains(&g));
    let calls_g = reached(ir, caller).into_iter().any(|expression| {
        matches!(
            expression,
            IrExpr::Call { callee, .. }
                if matches!(**callee, Callee::Local { function: f, .. } | Callee::LocalWithDefaults { function: f, .. } if f == g)
        )
    });
    assert!(!calls_g, "no call of the inline function remains");
    let declarations = reached(ir, caller)
        .into_iter()
        .filter(|expression| matches!(expression, IrExpr::Variable { .. }))
        .count();
    assert_eq!(
        declarations, 2,
        "the supplied argument and the omitted parameter"
    );
}

/// kotlinc's `inline fun g(f: () -> Int = { 7 }): Int = f()` and `fun caller(): Int = g()`: an
/// omitted spliced parameter whose default is a lambda literal is expanded like a literal argument.
#[test]
fn an_omitted_lambda_parameter_with_a_lambda_default_is_expanded_at_its_invocation() {
    let demo = demo_inlining(
        &[("g", &[T::Function0Int], T::Int), ("caller", &[], T::Int)],
        &["g"],
        |name, body| match name {
            "g" => {
                let seven = lambda(body, |body, target| {
                    let value = body.int(7);
                    vec![KlibIrStatement::Expression(lambda_return(
                        body, target, value,
                    ))]
                });
                body.default(0, seven);
                let invocation = invoke(body, 0);
                Some(vec![body.ret(invocation)])
            }
            _ => {
                let call = body.call_omitting("g", vec![None], T::Int);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    let caller = demo
        .lower(&mut unit, "caller", &["caller", "g"])
        .expect("the defaulted call expands");
    let ir = unit.ir();
    validated(ir);
    assert_no_function_value(ir, caller);
    let g = function_named(ir, "g");
    assert!(ir.inline_only_fns.contains(&g));
}

#[test]
fn a_declined_inline_expansion_leaves_its_function_id_free_for_an_ordinary_callable() {
    let demo = demo_inlining(
        &[
            ("loops", &[T::Int], T::Int),
            ("caller", &[T::Int], T::Int),
            ("plain", &[T::Int], T::Int),
        ],
        &["loops"],
        |name, body| match name {
            "loops" => {
                let argument = body.param(0);
                let call = body.call("loops", vec![argument], T::Int);
                Some(vec![body.ret(call)])
            }
            "caller" => {
                let argument = body.param(0);
                let call = body.call("loops", vec![argument], T::Int);
                Some(vec![body.ret(call)])
            }
            _ => sole_return(body),
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "loops"])
        .expect_err("a recursive inline function cannot be expanded");
    assert!(unit.ir().inline_fns.is_empty());
    assert!(unit.ir().inline_only_fns.is_empty());
    // The retry reuses the function id the declined lowering declared.
    let plain = demo
        .lower(&mut unit, "plain", &["plain"])
        .expect("an ordinary callable lowers");
    validated(unit.ir());
    assert!(!unit.ir().inline_only_fns.contains(&plain));
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![plain],
        "the ordinary callable is still emitted"
    );
}

#[test]
fn a_generic_inline_function_is_expanded_at_the_call_s_type_arguments() {
    let demo = demo_inlining(
        &[("id", &[T::P], T::P), ("caller", &[T::String], T::String)],
        &["id"],
        |name, body| match name {
            "id" => sole_return(body),
            _ => {
                let argument = body.param(0);
                let call = body.generic_call("id", vec![argument], T::String, T::String);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "id"])
        .expect("the generic inline call expands");
    let ir = unit.ir();
    validated(ir);
    let id = function_named(ir, "id");
    let caller = function_named(ir, "caller");
    assert_eq!(callers(ir, id), Vec::<FunId>::new());
    // The provider mints the formal's identity; the binding is keyed by it, not by its spelling.
    let crate::types::TyKind::TyParam(formal, _) = ir.functions[id as usize].params[0].kind()
    else {
        panic!("the declared parameter names the type parameter")
    };
    assert_eq!(
        ir.inline_call_type_arguments.values().collect::<Vec<_>>(),
        vec![&vec![(
            formal.as_str().to_owned(),
            crate::types::Ty::String
        )]],
        "the call binds the function's type parameter by its selected identity"
    );
    assert_eq!(
        ir.signatures[&id].type_params[0].semantic_name,
        formal.as_str()
    );
    // The copied body names no type parameter any more: its operand is held at the argument type.
    let unspecialized = reached(ir, caller)
        .into_iter()
        .filter(|expression| {
            matches!(expression, IrExpr::Variable { ty, .. }
                if matches!(ty.kind(), crate::types::TyKind::TyParam(..)))
        })
        .count();
    assert_eq!(unspecialized, 0);
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![caller]
    );
}

/// kotlinc's `inline fun <P> g(a: P, b: P = a): P = b` and `fun caller(x: String): String = g(x)`:
/// the call binds `P`, and the locals the expansion declares hold the supplied argument and the
/// omitted default at that type rather than at `P`.
#[test]
fn a_generic_inline_call_leaving_an_argument_to_its_default_binds_its_type_arguments() {
    let demo = demo_inlining(
        &[
            ("g", &[T::P, T::P], T::P),
            ("caller", &[T::String], T::String),
        ],
        &["g"],
        |name, body| match name {
            "g" => {
                let earlier = body.param(0);
                body.default(1, earlier);
                let result = body.param(1);
                Some(vec![body.ret(result)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.generic_call_omitting(
                    "g",
                    vec![Some(argument), None],
                    &[T::String],
                    T::String,
                );
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    let caller = demo
        .lower(&mut unit, "caller", &["caller", "g"])
        .expect("the defaulted generic call expands");
    let ir = unit.ir();
    validated(ir);
    assert_eq!(
        ir.inline_call_type_arguments.len(),
        1,
        "the call binds the function's type parameter"
    );
    let declarations = reached(ir, caller)
        .into_iter()
        .filter_map(|expression| match expression {
            IrExpr::Variable { ty, .. } => Some(*ty),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        declarations,
        vec![crate::types::Ty::String, crate::types::Ty::String],
        "the supplied argument and the omitted parameter are held at the argument type"
    );
}

#[test]
fn a_nested_generic_inline_call_binds_the_outer_formals_to_the_calls_type_arguments() {
    // caller(String) -> outer<P>(x) -> id<P>(x): the inner call binds id's formal to outer's formal,
    // which the outer splice must specialize to String before the inner call is expanded.
    let demo = demo_inlining(
        &[
            ("id", &[T::P], T::P),
            ("outer", &[T::P], T::P),
            ("caller", &[T::String], T::String),
        ],
        &["id", "outer"],
        |name, body| match name {
            "id" => sole_return(body),
            "outer" => {
                let argument = body.param(0);
                let call = body.generic_call("id", vec![argument], T::P, T::P);
                Some(vec![body.ret(call)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.generic_call("outer", vec![argument], T::String, T::String);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "outer", "id"])
        .expect("the nested generic inline calls expand");
    let ir = unit.ir();
    validated(ir);
    let caller = function_named(ir, "caller");
    let opaque = |ty: &crate::types::Ty| matches!(ty.kind(), crate::types::TyKind::TyParam(..));
    let unspecialized = reached(ir, caller)
        .into_iter()
        .filter(|expression| matches!(expression, IrExpr::Variable { ty, .. } if opaque(ty)))
        .count();
    assert_eq!(unspecialized, 0, "no copied operand keeps an opaque formal");
    let bound = ir
        .inline_call_type_arguments
        .values()
        .flatten()
        .map(|(_, ty)| *ty)
        .collect::<Vec<_>>();
    // `outer`'s own lowered body keeps the one binding written in terms of its formal; the copies in
    // `caller` bind String, including the nested call's.
    let (strings, opaque_bindings): (Vec<_>, Vec<_>) = bound
        .iter()
        .partition(|ty| **ty == crate::types::Ty::String);
    assert_eq!(
        strings.len(),
        2,
        "the call and its nested call bind String: {bound:?}"
    );
    assert_eq!(
        opaque_bindings.len(),
        1,
        "only the inline callee's own body is opaque: {bound:?}"
    );
    assert!(opaque_bindings.iter().all(opaque));
}

#[test]
fn a_declined_generic_inline_expansion_leaves_no_signature_on_a_reused_function_id() {
    let demo = demo_inlining(
        &[
            ("loops", &[T::P], T::P),
            ("caller", &[T::String], T::String),
            ("plain", &[T::Int], T::Int),
        ],
        &["loops"],
        |name, body| match name {
            "loops" | "caller" => {
                let argument = body.param(0);
                let ty = if name == "loops" { T::P } else { T::String };
                let call = body.generic_call("loops", vec![argument], T::String, ty);
                Some(vec![body.ret(call)])
            }
            _ => sole_return(body),
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "loops"])
        .expect_err("a recursive inline function cannot be expanded");
    assert!(unit.ir().signatures.is_empty());
    // The retry reuses the function id the declined lowering declared.
    let plain = demo
        .lower(&mut unit, "plain", &["plain"])
        .expect("an ordinary callable lowers");
    validated(unit.ir());
    assert!(!unit.ir().signatures.contains_key(&plain));
    assert_eq!(
        unit.callable_functions()
            .map(|(_, function)| function)
            .collect::<Vec<_>>(),
        vec![plain],
        "the ordinary callable is still emitted"
    );
}

/// `caller(a: Int): Int`, whose body is only a call of `forever(a: Int): Unit` (declared inline
/// when `inline`), whose body is a `while (true)` loop that leaves when `breaks`. A compiler
/// plugin that ran after the checker (atomicfu) serializes such a valued body.
fn ending_in_a_call_of_a_loop(inline: bool, breaks: bool) -> Demo {
    demo_inlining(
        &[
            ("forever", &[T::Int], T::Unit),
            ("caller", &[T::Int], T::Int),
        ],
        if inline { &["forever"] } else { &[] },
        move |name, body| match name {
            "forever" => {
                let statements = if breaks {
                    let leave = body.break_(1);
                    vec![KlibIrStatement::Expression(leave)]
                } else {
                    Vec::new()
                };
                let loop_body = body.block(statements, T::Unit);
                let condition = body.boolean(true);
                Some(vec![body.loop_(1, condition, loop_body, false)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call("forever", vec![argument], T::Unit);
                Some(vec![KlibIrStatement::Expression(call)])
            }
        },
    )
}

#[test]
fn a_valued_body_ending_in_a_call_of_an_inline_function_that_never_completes_lowers() {
    let demo = ending_in_a_call_of_a_loop(true, false);
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "forever"])
        .expect("the expansion never reaches the body's end");
    let ir = unit.ir();
    validated(ir);
    let forever = function_named(ir, "forever");
    let caller = function_named(ir, "caller");
    assert!(ir.inline_only_fns.contains(&forever));
    assert_eq!(callers(ir, forever), Vec::<FunId>::new());
    assert!(!ir.inline_only_fns.contains(&caller));
}

/// `caller(a: Int): Int`, whose body returns the call of `forever(a: Int)` (declared inline), whose
/// body is a `while (true)` loop. atomicfu's generated `moveForward` returns the call of its
/// `Unit`-typed `loop` helper so, as a `Boolean`; `forever` is typed `result`.
fn returning_a_call_of_a_loop(result: T) -> Demo {
    demo_inlining(
        &[
            ("forever", &[T::Int], result),
            ("caller", &[T::Int], T::Int),
        ],
        &["forever"],
        move |name, body| match name {
            "forever" => {
                let loop_body = body.block(Vec::new(), T::Unit);
                let condition = body.boolean(true);
                Some(vec![body.loop_(1, condition, loop_body, false)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call("forever", vec![argument], result);
                Some(vec![body.ret(call)])
            }
        },
    )
}

fn returns_in(ir: &IrFile) -> usize {
    ir.exprs
        .iter()
        .filter(|expression| matches!(expression, IrExpr::Return(_)))
        .count()
}

#[test]
fn a_return_of_a_call_of_an_inline_function_that_never_completes_lowers() {
    let demo = returning_a_call_of_a_loop(T::Unit);
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "forever"])
        .expect("the expansion never reaches the return's value");
    let ir = unit.ir();
    validated(ir);
    let forever = function_named(ir, "forever");
    let caller = function_named(ir, "caller");
    assert!(ir.inline_only_fns.contains(&forever));
    assert!(!ir.inline_only_fns.contains(&caller));
    // The call stands in the return's place: no `Unit` converts to `Int`, and no return carries it.
    assert_eq!(returns_in(ir), 0);
    assert_eq!(callers(ir, forever), Vec::<FunId>::new());
}

/// [`returning_a_call_of_a_loop`] with `forever` a top-level function private to its file, as
/// atomicfu's generated `loop` helper of a top-level `inline` function is.
#[test]
fn a_return_of_a_call_of_a_file_private_inline_function_that_never_completes_lowers() {
    let demo = demo_file_private_inlining(
        &[
            ("forever", &[T::Int], T::Unit),
            ("caller", &[T::Int], T::Int),
        ],
        &["forever"],
        &["forever"],
        |name, body| match name {
            "forever" => {
                let loop_body = body.block(Vec::new(), T::Unit);
                let condition = body.boolean(true);
                Some(vec![body.loop_(1, condition, loop_body, false)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call("forever", vec![argument], T::Unit);
                Some(vec![body.ret(call)])
            }
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller"])
        .expect("the file-private expansion never reaches the return's value");
    let ir = unit.ir();
    validated(ir);
    assert_eq!(returns_in(ir), 0);
}

#[test]
fn a_return_of_a_call_typed_as_the_result_stays_a_return() {
    let demo = returning_a_call_of_a_loop(T::Int);
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "forever"])
        .expect("a call of the result's type returns as any value does");
    let ir = unit.ir();
    validated(ir);
    assert_eq!(returns_in(ir), 1);
}

#[test]
fn a_valued_body_ending_in_a_call_that_can_return_declines() {
    // A loop the inline function's body breaks ends, and a call of a function that is not
    // inline returns when its callee does: either way the caller's body can reach its end.
    for (inline, breaks) in [(true, true), (false, false)] {
        assert_eq!(
            ending_in_a_call_of_a_loop(inline, breaks).declined("caller", &["caller", "forever"]),
            "the KLIB body of `demo.caller` (it ends without a `return`)",
            "inline {inline}, breaks {breaks}"
        );
    }
}

/// `caller(a: Int): Int`, whose body is only a call of `finish(a: Int): Unit`, declared inline,
/// whose body is a `while (true)` loop that returns from `finish` itself. That `return` ends the
/// expansion and continues the caller, which then reaches the end of its valued body.
#[test]
fn a_valued_body_ending_in_a_call_of_an_inline_loop_that_returns_declines() {
    let demo = demo_inlining(
        &[
            ("finish", &[T::Int], T::Unit),
            ("caller", &[T::Int], T::Int),
        ],
        &["finish"],
        move |name, body| match name {
            "finish" => {
                let argument = body.param(0);
                let unit = body.coerced(argument);
                let leave = body.return_(unit);
                let loop_body = body.block(vec![KlibIrStatement::Expression(leave)], T::Unit);
                let condition = body.boolean(true);
                Some(vec![body.loop_(1, condition, loop_body, false)])
            }
            _ => {
                let argument = body.param(0);
                let call = body.call("finish", vec![argument], T::Unit);
                Some(vec![KlibIrStatement::Expression(call)])
            }
        },
    );
    assert_eq!(
        demo.declined("caller", &["caller", "finish"]),
        "the KLIB body of `demo.caller` (it ends without a `return`)"
    );
}

/// `caller(a: Int): Int`, whose body is only the expansion a producer that inlines before it
/// serializes leaves of a call of an inline function whose body is a `while (true)` loop: the
/// container of the call's arguments holding the returnable block of the inlined body. The loop
/// leaves the block when `leaves_block`, through a `return` naming it.
fn ending_in_an_inlined_loop(leaves_block: bool) -> Demo {
    demo_inlining(&[("caller", &[T::Int], T::Int)], &[], move |_, body| {
        let frame = local_symbol(KlibIrSymbolKind::ReturnableBlock, 500);
        let statements = if leaves_block {
            let value = body.param(0);
            let leave = body.expr(
                T::Nothing,
                KlibIrExprKind::Return {
                    target: frame.clone(),
                    value,
                },
            );
            vec![KlibIrStatement::Expression(leave)]
        } else {
            Vec::new()
        };
        let loop_body = body.block(statements, T::Unit);
        let condition = body.boolean(true);
        let forever = body.loop_(1, condition, loop_body, false);
        let ty = if leaves_block { T::Int } else { T::Unit };
        let inlined = body.expr(
            ty,
            KlibIrExprKind::ReturnableBlock {
                symbol: frame,
                statements: vec![forever],
                origin: None,
            },
        );
        let arguments = body.expr(
            ty,
            KlibIrExprKind::Block {
                statements: vec![KlibIrStatement::Expression(inlined)],
                origin: Some("INLINE_ARGS_CONTAINER".to_owned()),
            },
        );
        Some(vec![KlibIrStatement::Expression(arguments)])
    })
}

#[test]
fn a_valued_body_ending_in_an_inlined_body_that_never_completes_lowers() {
    let demo = ending_in_an_inlined_loop(false);
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller"])
        .expect("the inlined loop never reaches the body's end");
    validated(unit.ir());
}

#[test]
fn a_valued_body_ending_in_an_inlined_body_its_block_returns_from_declines() {
    assert_eq!(
        ending_in_an_inlined_loop(true).declined("caller", &["caller"]),
        "the KLIB body of `demo.caller` (it ends without a `return`)"
    );
}

/// `caller(a: Int): Int`, whose body is only the expansion a producer that inlines before it
/// serializes leaves of a call of an inline function whose body is a `while (true)` loop. As
/// kotlinc writes it, the inlined body ends after the loop with a `return` naming its block,
/// which the loop never reaches.
fn ending_in_an_inlined_loop_then_an_unreachable_return() -> Demo {
    demo_inlining(&[("caller", &[T::Int], T::Int)], &[], move |_, body| {
        let frame = local_symbol(KlibIrSymbolKind::ReturnableBlock, 500);
        let loop_body = body.block(Vec::new(), T::Unit);
        let condition = body.boolean(true);
        let forever = body.loop_(1, condition, loop_body, false);
        let value = body.param(0);
        let unreachable = body.expr(
            T::Nothing,
            KlibIrExprKind::Return {
                target: frame.clone(),
                value,
            },
        );
        let expansion = body.expr(
            T::Int,
            KlibIrExprKind::InlinedFunctionBlock {
                inlined_function: None,
                file: std::sync::Arc::new(KlibIrFileEntry {
                    name: String::new(),
                    line_start_offsets: Vec::new(),
                    first_relevant_line_index: 0,
                }),
                start_offset: -1,
                end_offset: -1,
                statements: vec![forever, KlibIrStatement::Expression(unreachable)],
                origin: None,
            },
        );
        let inlined = body.expr(
            T::Int,
            KlibIrExprKind::ReturnableBlock {
                symbol: frame,
                statements: vec![KlibIrStatement::Expression(expansion)],
                origin: None,
            },
        );
        let arguments = body.expr(
            T::Int,
            KlibIrExprKind::Block {
                statements: vec![KlibIrStatement::Expression(inlined)],
                origin: Some("INLINE_ARGS_CONTAINER".to_owned()),
            },
        );
        Some(vec![KlibIrStatement::Expression(arguments)])
    })
}

#[test]
fn a_valued_body_ending_in_an_inlined_loop_before_its_blocks_return_lowers() {
    let demo = ending_in_an_inlined_loop_then_an_unreachable_return();
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller"])
        .expect("the return after the inlined loop is never reached");
    validated(unit.ir());
}

/// An inline function whose body suspends through a `suspendCoroutineUninterceptedOrReturn` block
/// is expanded at two roots of one unit, each by its own expansion run. The block belongs to the
/// function's body, so the first run must leave it for the second's expansion.
#[test]
fn a_suspension_block_an_inline_body_creates_survives_the_expansion_of_the_roots_before_another() {
    use crate::ir::IrIntrinsicSuspensionPoint;
    use crate::types::Ty;

    fn function(ret: Ty, body: u32) -> crate::ir::IrFunction {
        crate::ir::IrFunction {
            name: "f".to_owned(),
            params: Vec::new(),
            ret,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }
    fn call_of(ir: &mut IrFile, callee: FunId) -> u32 {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(callee)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.add_fun(function(Ty::Int, call));
        call
    }

    let mut ir = IrFile::default();
    // inline fun suspending() = suspendCoroutineUninterceptedOrReturn<Int> { 7 }
    let seven = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
    let block = ir.add_fun(function(Ty::Int, seven));
    let created = ir.add_expr(IrExpr::Lambda {
        impl_fn: block,
        arity: 0,
        captures: Vec::new(),
        sam: None,
        inline_body: None,
    });
    let suspension = ir.add_expr(IrExpr::InvokeFunction {
        func: created,
        args: Vec::new(),
        params: Vec::new(),
        ret: Ty::Int,
        owner: None,

        stray_argument_end: false,
    });
    ir.intrinsic_suspension_points.insert(
        suspension,
        IrIntrinsicSuspensionPoint {
            result: Ty::Int,
            kept_call: None,
        },
    );
    let suspending = ir.add_fun(function(Ty::Int, suspension));
    ir.inline_only_fns.insert(suspending);
    ir.suspend_funs.push(suspending);
    ir.facts_mut(suspending).params = Some(crate::ir::FnParamInfo::source_names(Vec::new()));

    let first_site = ir.exprs.len();
    call_of(&mut ir, suspending);
    super::super::body_unit::inline_functions::expand_calls_from(&mut ir, first_site)
        .expect("the first root expands the suspension block");
    let second_site = ir.exprs.len();
    call_of(&mut ir, suspending);
    super::super::body_unit::inline_functions::expand_calls_from(&mut ir, second_site)
        .expect("the second root expands the same suspension block again");
}

/// The expansion of a call of a suspend inline function replaces the call with its body, so the
/// site is no longer a suspension point: the expanded body's own suspensions are the points the
/// coroutine rewrite splits at, and a leftover registration makes it treat the whole body as one.
#[test]
fn an_expanded_call_site_is_no_longer_registered_as_a_suspension() {
    use crate::types::Ty;

    fn function(ret: Ty, body: u32) -> crate::ir::IrFunction {
        crate::ir::IrFunction {
            name: "f".to_owned(),
            params: Vec::new(),
            ret,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }

    let mut ir = IrFile::default();
    // suspend inline fun suspending() = 7
    let seven = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
    let suspending = ir.add_fun(function(Ty::Int, seven));
    ir.inline_only_fns.insert(suspending);
    ir.suspend_funs.push(suspending);
    ir.facts_mut(suspending).params = Some(crate::ir::FnParamInfo::source_names(Vec::new()));

    let site = ir.exprs.len();
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(suspending)),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    ir.add_fun(function(Ty::Int, call));
    ir.suspend_calls.insert(call, Ty::Int);
    super::super::body_unit::inline_functions::expand_calls_from(&mut ir, site)
        .expect("the call expands");
    assert!(matches!(ir.expr(call), IrExpr::Block { .. }));
    assert_eq!(ir.suspend_calls.get(&call), None);
}

/// A call of a function a plugin defines as a marker stands as a placeholder over its expansion,
/// so the call that expands the enclosing library body can put the plugin's code there.
#[test]
fn a_call_of_a_plugin_marker_function_stands_as_a_placeholder_over_its_expansion() {
    use crate::plugins::PluginMarkerStub;
    use crate::types::Ty;

    static STUB: PluginMarkerStub = PluginMarkerStub {
        marker: "demo.marker",
        consumed: 1,
        reads_loaded_operand: false,
    };
    fn marker_function(ir: &mut IrFile) -> FunId {
        // inline fun <reified T> marker() = 7
        let seven = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
        let marker = ir.add_fun(crate::ir::IrFunction {
            name: "marker".to_owned(),
            params: Vec::new(),
            ret: Ty::Int,
            body: Some(seven),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.inline_only_fns.insert(marker);
        ir.facts_mut(marker).params = Some(crate::ir::FnParamInfo::source_names(Vec::new()));
        ir.facts_mut(marker).reified_marker = Some(crate::ir::ReifiedMarkerFunction {
            plugin: "demo",
            marker: &STUB,
        });
        marker
    }
    fn call_of(ir: &mut IrFile, callee: FunId) -> (usize, u32) {
        let site = ir.exprs.len();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(callee)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        (site, call)
    }

    let mut ir = IrFile::default();
    let marker = marker_function(&mut ir);
    let (site, call) = call_of(&mut ir, marker);
    ir.inline_call_type_arguments
        .insert(call, vec![("T".to_owned(), Ty::obj("demo/Foo"))]);
    super::super::body_unit::inline_functions::expand_calls_from(&mut ir, site)
        .expect("the marker call expands");
    let IrExpr::PluginPlaceholder {
        plugin,
        kind,
        exprs,
        types,
        ..
    } = ir.expr(call).clone()
    else {
        panic!(
            "the marker call stands as a placeholder: {:?}",
            ir.expr(call)
        );
    };
    assert_eq!((plugin, kind), ("demo", "demo.marker"));
    assert_eq!(types, vec![Ty::obj("demo/Foo")]);
    let [expansion] = exprs.as_slice() else {
        panic!("one operand, the expansion: {exprs:?}");
    };
    assert!(matches!(ir.expr(*expansion), IrExpr::Block { .. }));
}

/// A marker call that does not bind exactly one type argument has no type for the plugin to plan.
#[test]
fn a_plugin_marker_call_without_its_type_argument_is_declined() {
    use crate::plugins::PluginMarkerStub;
    use crate::types::Ty;

    static STUB: PluginMarkerStub = PluginMarkerStub {
        marker: "demo.marker",
        consumed: 1,
        reads_loaded_operand: false,
    };
    let mut ir = IrFile::default();
    let seven = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
    let marker = ir.add_fun(crate::ir::IrFunction {
        name: "marker".to_owned(),
        params: Vec::new(),
        ret: Ty::Int,
        body: Some(seven),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.inline_only_fns.insert(marker);
    ir.facts_mut(marker).params = Some(crate::ir::FnParamInfo::source_names(Vec::new()));
    ir.facts_mut(marker).reified_marker = Some(crate::ir::ReifiedMarkerFunction {
        plugin: "demo",
        marker: &STUB,
    });
    let site = ir.exprs.len();
    ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(marker)),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    let declined = super::super::body_unit::inline_functions::expand_calls_from(&mut ir, site)
        .expect_err("the plugin has no type to plan for");
    assert!(
        format!("{declined:?}").contains("does not bind exactly one type argument"),
        "{declined:?}"
    );
}
