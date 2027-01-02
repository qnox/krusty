//! Where a same-module `suspend inline` callee places the suspend lambdas a call passes it.
//!
//! The inliner places an inline lambda wherever the callee's compiled body uses it ([`super`]).
//! A same-module callee's compiled body only exists once emission starts, after the coroutine
//! lowering that needs the answer, so the answer is read from the callee's checked body instead:
//! the one that body is compiled from, by the same rule. An `invoke` of the parameter is a use in
//! the callee's frame, whether it is written there or in a lambda the body hands to an inline call,
//! and a capture of it by a lambda the callee realizes as an object (a suspend lambda it passes to a
//! suspend function, as `coroutineScope { … }`'s block) is a use by that object's method.

use crate::inline_parameters::is_inline_parameter;
use crate::suspend::cps::{call_arguments, calls_an_inline_function};
use krusty::fx_hash::HashSet;
use krusty::ir::{for_each_child, ExprId, InlineLambdaPlacement, IrExpr, IrFile};

/// The uses of one inline parameter of the callee.
#[derive(Default)]
struct Uses {
    invoked: bool,
    retained: bool,
    /// A use the inliner does not place: the value stored, passed on, or returned.
    other: bool,
}

/// Where the body of the same-module function `callee` places the lambdas bound to the parameters
/// at `parameters` (positions among the call's operands, a dispatch receiver excluded). `Err`
/// names a use the inliner does not place.
pub(super) fn placements(
    ir: &IrFile,
    callee: u32,
    parameters: &[usize],
) -> Result<Vec<InlineLambdaPlacement>, String> {
    let function = &ir.functions[callee as usize];
    let Some(body) = function.body else {
        return Err(format!("{} has no body to read", function.name));
    };
    // A member's `this` is value 0 and its parameters follow.
    let first = u32::from(function.dispatch_receiver.is_some() && !function.is_static);
    parameters
        .iter()
        .map(|&position| {
            let mut uses = Uses::default();
            collect(
                ir,
                body,
                first + position as u32,
                &mut HashSet::default(),
                &mut uses,
            );
            match (uses.invoked, uses.retained, uses.other) {
                (_, _, true) => Err(format!(
                    "inline lambda {position} of {} has a use the inliner does not place",
                    function.name
                )),
                (true, true, false) => Ok(InlineLambdaPlacement::InvokedAndRetained),
                (true, false, false) => Ok(InlineLambdaPlacement::Invoked),
                (false, true, false) => Ok(InlineLambdaPlacement::Retained),
                (false, false, false) => Ok(InlineLambdaPlacement::Unused),
            }
        })
        .collect()
}

/// Whether `expression` reads value `index` of the body being walked.
fn reads(ir: &IrFile, expression: ExprId, index: u32) -> bool {
    matches!(ir.expr(expression), IrExpr::GetValue(value) if *value == index)
}

/// Record how `body`, which numbers its own values, uses its value `index`.
fn collect(ir: &IrFile, body: ExprId, index: u32, seen: &mut HashSet<ExprId>, uses: &mut Uses) {
    if !seen.insert(body) {
        return;
    }
    match ir.expr(body) {
        IrExpr::GetValue(value) if *value == index => uses.other = true,
        IrExpr::InvokeFunction { func, args, .. } if reads(ir, *func, index) => {
            uses.invoked = true;
            for &argument in args {
                collect(ir, argument, index, seen, uses);
            }
        }
        IrExpr::Lambda { captures, .. } => {
            // A lambda no inline call splices is an object: its method uses what it captures.
            for &capture in captures {
                if reads(ir, capture, index) {
                    uses.retained = true;
                } else {
                    collect(ir, capture, index, seen, uses);
                }
            }
        }
        IrExpr::New { args, .. } => {
            // An anonymous object the body constructs reads what it captures in its methods.
            for &argument in args {
                if reads(ir, argument, index) {
                    uses.retained = true;
                } else {
                    collect(ir, argument, index, seen, uses);
                }
            }
        }
        IrExpr::Call { .. } | IrExpr::MethodCall { .. } if calls_an_inline_function(ir, body) => {
            let args = call_arguments(ir, body).unwrap_or_default();
            for (position, &argument) in args.iter().enumerate() {
                match ir.expr(argument) {
                    IrExpr::Lambda {
                        captures,
                        inline_body: Some(inner),
                        ..
                    } if is_inline_parameter(ir, body, position) == Some(true) => {
                        // The argument's body is spliced here: its captures are this body's values.
                        for (capture_position, &capture) in captures.iter().enumerate() {
                            if reads(ir, capture, index) {
                                collect(ir, *inner, capture_position as u32, seen, uses);
                            } else {
                                collect(ir, capture, index, seen, uses);
                            }
                        }
                    }
                    _ => collect(ir, argument, index, seen, uses),
                }
            }
            let mut others = Vec::new();
            for_each_child(&ir.exprs, body, &mut |child| {
                if !args.contains(&child) {
                    others.push(child);
                }
            });
            for child in others {
                collect(ir, child, index, seen, uses);
            }
        }
        _ => {
            let mut children = Vec::new();
            for_each_child(&ir.exprs, body, &mut |child| children.push(child));
            for child in children {
                collect(ir, child, index, seen, uses);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{Callee, IrFunction};
    use krusty::libraries::InlineKind;
    use krusty::types::{type_name, Ty};

    /// A file whose function 0 is a static callee with `parameters` parameters and `body`.
    fn callee(ir: &mut IrFile, body: ExprId) {
        ir.functions.push(IrFunction {
            name: "callee".to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
    }

    fn lambda(ir: &mut IrFile, captures: Vec<ExprId>, inline_body: Option<ExprId>) -> ExprId {
        ir.add_expr(IrExpr::Lambda {
            impl_fn: 1,
            arity: 0,
            captures,
            sam: None,
            inline_body,
        })
    }

    fn invoke(ir: &mut IrFile, value: u32) -> ExprId {
        let func = ir.add_expr(IrExpr::GetValue(value));
        ir.add_expr(IrExpr::InvokeFunction {
            func,
            args: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            owner: None,
            stray_argument_end: false,
        })
    }

    /// A call to an ordinary function: nothing in it is spliced.
    fn ordinary_call(ir: &mut IrFile, argument: ExprId) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("LibKt"),
                name: "scoped".to_owned(),
                descriptor: "(Lkotlin/jvm/functions/Function1;)V".to_owned(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![argument],
        })
    }

    #[test]
    fn a_parameter_the_body_invokes_runs_in_the_callers_frame() {
        let mut ir = IrFile::default();
        let call = invoke(&mut ir, 0);
        callee(&mut ir, call);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::Invoked])
        );
    }

    #[test]
    fn a_parameter_handed_to_a_suspend_lambda_of_the_body_is_retained() {
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let object = lambda(&mut ir, vec![parameter], None);
        let call = ordinary_call(&mut ir, object);
        callee(&mut ir, call);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::Retained])
        );
    }

    #[test]
    fn a_parameter_passed_through_a_spliced_lambda_is_found_in_its_body() {
        // `callee(f) { inline { scoped { f } } }`: the lambda `inline` splices captures `f` as its
        // value 0, and the object built inside it captures that.
        let mut ir = IrFile::default();
        let inner_parameter = ir.add_expr(IrExpr::GetValue(0));
        let object = lambda(&mut ir, vec![inner_parameter], None);
        let inner_call = ordinary_call(&mut ir, object);
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let spliced = lambda(&mut ir, vec![parameter], Some(inner_call));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("kotlin/StandardKt"),
                name: "run".to_owned(),
                descriptor: "(Lkotlin/jvm/functions/Function0;)Ljava/lang/Object;".to_owned(),
                inline: InlineKind::CanInline,
            }),
            dispatch_receiver: None,
            args: vec![spliced],
        });
        ir.call_inline_modifiers.insert(
            call,
            Box::new([krusty::types::InlineParameterModifier::None]),
        );
        ir.call_declared_params
            .insert(call, Box::new([Ty::fun(Vec::new(), Ty::Unit)]));
        callee(&mut ir, call);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::Retained])
        );
    }

    #[test]
    fn a_parameter_both_invoked_and_retained_runs_in_the_frame_and_the_object() {
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let object = lambda(&mut ir, vec![parameter], None);
        let call = ordinary_call(&mut ir, object);
        let invoked = invoke(&mut ir, 0);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call, invoked],
            value: None,
        });
        callee(&mut ir, body);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::InvokedAndRetained])
        );
    }

    #[test]
    fn a_parameter_captured_by_an_object_the_body_constructs_is_retained() {
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let object = ir.add_expr(IrExpr::New {
            internal: type_name("Holder"),
            args: vec![parameter],
            ctor_params: None,
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::default(),
            default_prefix_count: 0,
        });
        callee(&mut ir, object);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::Retained])
        );
    }

    #[test]
    fn a_parameter_the_body_stores_is_a_use_the_inliner_does_not_place() {
        let mut ir = IrFile::default();
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        let call = ordinary_call(&mut ir, parameter);
        callee(&mut ir, call);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Err("inline lambda 0 of callee has a use the inliner does not place".to_owned())
        );
    }

    #[test]
    fn a_parameter_the_body_never_reads_is_unused() {
        let mut ir = IrFile::default();
        let unit = ir.add_expr(IrExpr::UnitInstance);
        callee(&mut ir, unit);
        assert_eq!(
            placements(&ir, 0, &[0]),
            Ok(vec![InlineLambdaPlacement::Unused])
        );
    }
}
