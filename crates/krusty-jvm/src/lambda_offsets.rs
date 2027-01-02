//! kotlinc's JVM `PatchLambdaOffsetsLowering`: a lambda literal takes the position of the nearest
//! call that encloses it, so stepping stops on the call, not on the line the lambda opens on.
//!
//! It is a JVM lowering and runs after the IR plugins, so a call a plugin wraps around a lambda
//! (Compose's `rememberComposableLambda`) is the nearest call. Common lowering keeps every lambda
//! at its own source position; only this pass moves it.
//!
//! The call is the nearest one on the path from the lambda up to its enclosing declaration, however
//! deep the lambda sits in its arguments (through a constructor call, a conditional or a block). A
//! direct field read or write is not a call. An
//! array factory (`arrayOf`) is that call too: common lowering has already replaced it with the
//! vararg whose instructions take the first element's line, and the factory's own line is the
//! vararg's factory line. A local variable's initializer is a declaration of its own, and so are a
//! `when` subject and a destructuring container, which lowering stores in variables. A lambda's or
//! a local function's body is a function of its own and has no parent here. A lambda with no
//! enclosing call keeps its own position, and so do an anonymous function (`fun() { }`) and a
//! lambda converted to a functional interface, whose instance kotlinc creates at the lambda.
//!
//! Common lowering has already expanded inline calls, immediate lambda invocations, operand-bound
//! calls and `tailrec` steps into blocks whose operand temporaries live in
//! `IrFile::call_operand_bindings`. Those bindings still evaluate operands of the call that owns
//! the block, so the walk crosses them to that call; an inlined callee or lambda body inside the
//! block, and an omitted inline default copied from the callee, remain separate declaration
//! boundaries matching kotlinc's pre-inlining pass.
//!
//! A lambda's captures are the reads its creation makes, not source expressions: kotlinc
//! materializes them after this lowering, at the lambda's patched position, so they move with it.

use krusty::ir::{
    ExprId, FunId, IrCheckedOperation, IrDebugLocalProvenance, IrExpr, IrFile, IrInlineLocalRole,
    IrTypeOp,
};

use crate::lambda_classes::{LambdaMethods, RealizedLambdaLiteralSite};
use crate::property_realizations::{PropertyRealization, PropertyRealizations};
use krusty::jvm::inline::PropertyAccess;

/// How stepping from a `Block` operand or body decides the enclosing call search.
enum BlockStep {
    Call(Option<u32>),
    Stop,
    Continue,
}

/// Move each lambda literal to the line of the call nearest above it.
pub(crate) fn patch(
    ir: &mut IrFile,
    properties: &PropertyRealizations,
    lambda_methods: &LambdaMethods,
) {
    let parents = parents(ir);
    let mut patched: Vec<(ExprId, Option<FunId>, u32)> = Vec::new();
    let mut seen = vec![false; ir.exprs.len()];

    for index in 0..ir.exprs.len() {
        let lambda = ExprId::try_from(index).expect("an expression id fits u32");
        let IrExpr::Lambda {
            impl_fn, sam: None, ..
        } = ir.expr(lambda)
        else {
            continue;
        };
        if !ir.is_lambda_literal(*impl_fn) {
            continue;
        }
        if let Some(line) = enclosing_line(ir, properties, &parents, lambda) {
            seen[lambda as usize] = true;
            patched.push((lambda, None, line));
        }
    }

    for &RealizedLambdaLiteralSite { node, class_invoke } in lambda_methods.realized_literal_sites()
    {
        if (node as usize) >= ir.exprs.len() || seen[node as usize] {
            continue;
        }
        if let Some(line) = enclosing_line(ir, properties, &parents, node) {
            seen[node as usize] = true;
            patched.push((node, class_invoke, line));
        }
    }

    for (node, class_invoke, line) in patched {
        let old_line = ir.source_line(node);
        ir.set_source_line(node, line);
        match ir.expr(node) {
            IrExpr::Lambda { captures, .. } => {
                for capture in captures.clone() {
                    ir.set_source_line(capture, line);
                }
            }
            IrExpr::New { args, .. } => {
                for capture in args.clone() {
                    ir.set_source_line(capture, line);
                }
            }
            _ => {}
        }
        if let Some(fid) = class_invoke {
            ir.function_position_mut(fid).decl_line = Some(line);
        }
        let mut current = node;
        while let Some(parent) = parents[current as usize] {
            let copied_wrapper = match ir.expr(parent) {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg == current,
                IrExpr::Variable {
                    init: Some(init),
                    named: false,
                    ..
                } => *init == current && ir.call_operand_bindings.contains(&parent),
                _ => false,
            };
            if !copied_wrapper || ir.source_line(parent) != old_line {
                break;
            }
            ir.set_source_line(parent, line);
            current = parent;
        }
    }
}

/// The parent of every expression that is another expression's direct child.
fn parents(ir: &IrFile) -> Vec<Option<ExprId>> {
    let mut parents = vec![None; ir.exprs.len()];
    for index in 0..ir.exprs.len() {
        let parent = ExprId::try_from(index).expect("an expression id fits u32");
        krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
            parents[child as usize].get_or_insert(parent);
        });
    }
    parents
}

/// The line of the nearest call above `lambda`, unless a declaration comes first.
fn enclosing_line(
    ir: &IrFile,
    properties: &PropertyRealizations,
    parents: &[Option<ExprId>],
    lambda: ExprId,
) -> Option<u32> {
    let mut child = lambda;
    let mut current = parents[lambda as usize]?;
    loop {
        // The body an inline lambda argument keeps is a function of its own, as a lambda's body
        // is: a lambda written inside it has no call above it.
        if matches!(
            ir.expr(current),
            IrExpr::Lambda { inline_body: Some(body), .. } if *body == child
        ) {
            return None;
        }
        if matches!(ir.expr(current), IrExpr::Variable { .. }) {
            // A real local variable, `when` subject, destructuring container, or omitted inline
            // parameter default stops the search: in kotlinc's pre-inlining pass the default lives
            // on the callee's parameter declaration rather than as a call operand at the call site.
            // Any other lowered call-operand binding only evaluates an operand before checking the
            // block that owns it.
            if !ir.call_operand_bindings.contains(&current)
                || is_omitted_inline_default(ir, current)
            {
                return None;
            }
            child = current;
            current = parents[current as usize]?;
            continue;
        }
        if matches!(ir.expr(current), IrExpr::Block { .. }) {
            match block_step(ir, properties, parents, current, child) {
                BlockStep::Call(line) => return line,
                BlockStep::Stop => return None,
                BlockStep::Continue => {
                    child = current;
                    current = parents[current as usize]?;
                    continue;
                }
            }
        }
        // The factory call's line. The vararg's source line is its first element's, which is
        // where the array instructions are marked; a lambda among the elements still takes the
        // call. A vararg argument has no factory line of its own and is not a call: the lambda
        // looks on to the call the argument belongs to.
        if matches!(ir.expr(current), IrExpr::Vararg { .. }) {
            match ir.factory_line(current) {
                Some(line) => return Some(line),
                None => {
                    child = current;
                    current = parents[current as usize]?;
                }
            }
            continue;
        }
        // A direct field read or write is `IrGetField` / `IrPutField`, not an `IrCall`. The
        // realization passes have already recorded that choice: an external field in
        // `property_external_accessors`, a module `@JvmField` as a physical field access. A
        // getter or setter is a call and is not one of those.
        if is_direct_field(ir, properties, current) {
            child = current;
            current = parents[current as usize]?;
            continue;
        }
        if is_call(ir.expr(current)) {
            return ir.source_line(current);
        }
        child = current;
        current = parents[current as usize]?;
    }
}

/// Whether `block` owns `child` as a call operand, acts as an inline body boundary or lets an
/// expression inside continue up to its enclosing AST parent.
fn block_step(
    ir: &IrFile,
    properties: &PropertyRealizations,
    parents: &[Option<ExprId>],
    block: ExprId,
    child: ExprId,
) -> BlockStep {
    let IrExpr::Block { stmts, value } = ir.expr(block) else {
        unreachable!("block_step only inspects Block expressions");
    };
    if !ir.call_operand_bindings.contains(&child) {
        if crate::line_numbers::realizes_inlined_call(ir, block)
            || crate::line_numbers::is_direct_invoke_block(ir, block)
            || has_inline_frame_marker(ir, stmts)
        {
            return BlockStep::Stop;
        }
        return BlockStep::Continue;
    }
    if crate::line_numbers::realizes_inlined_call(ir, block) {
        return BlockStep::Call(ir.source_line(block));
    }
    if crate::line_numbers::is_direct_invoke_block(ir, block) {
        return BlockStep::Call(ir.source_line(block));
    }
    if let Some(outer) = two_layer_inline_wrapper(ir, parents, block) {
        return BlockStep::Call(ir.source_line(outer));
    }
    if let Some(result) = *value {
        if matches!(ir.expr(result), IrExpr::Vararg { .. }) {
            if let Some(line) = ir.factory_line(result) {
                return BlockStep::Call(Some(line));
            }
        } else if is_call(ir.expr(result)) && !is_direct_field(ir, properties, result) {
            return BlockStep::Call(ir.source_line(result).or_else(|| ir.source_line(block)));
        }
    }
    if has_inline_frame_marker(ir, stmts) {
        return BlockStep::Call(ir.source_line(block));
    }
    if value.is_none()
        && stmts
            .last()
            .is_some_and(|&statement| matches!(ir.expr(statement), IrExpr::Continue { .. }))
    {
        if let Some(line) = ir.statement_line(child) {
            return BlockStep::Call(Some(line));
        }
    }
    BlockStep::Continue
}

/// Whether `expression` is a temporary holding a copy of an omitted inline parameter default.
fn is_omitted_inline_default(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.debug_local_provenance(expression),
        Some(IrDebugLocalProvenance::InlineValue {
            role: IrInlineLocalRole::DefaultedValue,
            ..
        })
    )
}

/// Whether `stmts` contains a marker opening an inlined function or lambda frame.
fn has_inline_frame_marker(ir: &IrFile, stmts: &[ExprId]) -> bool {
    stmts
        .iter()
        .any(|&statement| matches!(ir.expr(statement), IrExpr::InlineFrameMarker))
}

/// When an inline call wraps its expanded callee block inside an outer block holding normalized
/// call-operand statements, the inline call provenance sits on that outer wrapper.
fn two_layer_inline_wrapper(
    ir: &IrFile,
    parents: &[Option<ExprId>],
    block: ExprId,
) -> Option<ExprId> {
    let outer = parents[block as usize]?;
    let IrExpr::Block {
        stmts: outer_stmts,
        value: Some(inner),
    } = ir.expr(outer)
    else {
        return None;
    };
    (*inner == block
        && crate::line_numbers::realizes_inlined_call(ir, outer)
        && !outer_stmts.is_empty()
        && outer_stmts
            .iter()
            .all(|statement| ir.call_operand_bindings.contains(statement)))
    .then_some(outer)
}

/// Whether realization selected a field load or store for this property operation.
fn is_direct_field(ir: &IrFile, properties: &PropertyRealizations, expression: ExprId) -> bool {
    let (IrExpr::PropertyRead { operation, .. } | IrExpr::PropertyWrite { operation, .. }) =
        ir.expr(expression)
    else {
        return false;
    };
    [*operation, Some(expression)]
        .into_iter()
        .flatten()
        .any(|operation| {
            ir.property_external_accessors.contains_key(&operation)
                || matches!(
                    properties.get(operation),
                    Some(PropertyRealization::Physical(PropertyAccess::Field { .. }))
                )
        })
}

/// Whether kotlinc realizes `expression` as an `IrCall`: a function, accessor, operator or
/// function-value invocation. A constructor call (`IrConstructorCall`, a delegating one included)
/// is not: a lambda among its arguments looks past it. An array factory is a vararg by the time
/// this pass runs; [`enclosing_line`] reads the call line it kept.
fn is_call(expression: &IrExpr) -> bool {
    match expression {
        IrExpr::Checked(operation) => matches!(&**operation, IrCheckedOperation::Call { .. }),
        IrExpr::Call { .. }
        | IrExpr::MethodCall { .. }
        | IrExpr::InvokeFunction { .. }
        | IrExpr::PropertyRead { .. }
        | IrExpr::PropertyWrite { .. }
        | IrExpr::PrimitiveBinOp { .. }
        | IrExpr::PrimitiveNeg { .. }
        | IrExpr::Equality { .. }
        | IrExpr::NewArray { .. }
        | IrExpr::EnumValueOf { .. } => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::{OriginId, SyntheticOriginKind};
    use krusty::ir::{IrConst, IrFunction, IrLambdaForm, IrLambdaOrigin, IrNodeOrigin};
    use krusty::types::{type_name, Ty};

    fn add_lambda_literal(ir: &mut IrFile, line: u32, captures: Vec<ExprId>) -> ExprId {
        let impl_fn = ir.add_fun(IrFunction {
            name: "lambda".into(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.lambda_origins.insert(
            impl_fn,
            IrLambdaOrigin {
                identity: impl_fn,
                lexical_owner: None,
                enclosing_name: "test".into(),
                binding_name: None,
                ordinal: impl_fn,
                implementation_name: "test".into(),
                implementation_ordinal: impl_fn,
                receiver_parameter: None,
                label: None,
                form: IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                enhanced_result: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn,
            arity: 0,
            captures,
            sam: None,
            inline_body: None,
        });
        ir.set_source_line(lambda, line);
        lambda
    }

    fn add_binding(ir: &mut IrFile, index: u32, init: ExprId, call_operand: bool) -> ExprId {
        let binding = ir.add_expr(IrExpr::Variable {
            index,
            ty: Ty::obj("kotlin/Any"),
            init: Some(init),
            named: true,
        });
        if call_operand {
            ir.call_operand_bindings.insert(binding);
        }
        binding
    }

    fn add_pair_new(ir: &mut IrFile, first: ExprId) -> ExprId {
        let second = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        ir.add_expr(IrExpr::New {
            internal: type_name("kotlin/Pair"),
            args: vec![first, second],
            ctor_params: Some(vec![Ty::obj("kotlin/Any"), Ty::Int]),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    fn add_invoke(ir: &mut IrFile, args: Vec<ExprId>, line: u32) -> ExprId {
        let func = ir.add_expr(IrExpr::GetValue(0));
        let call = ir.add_expr(IrExpr::InvokeFunction {
            func,
            args,
            params: vec![Ty::obj("kotlin/Any")],
            ret: Ty::Int,
            owner: None,
        });
        ir.set_source_line(call, line);
        call
    }

    #[test]
    fn patches_lambda_and_captures_in_inlined_call_operand_binding() {
        let mut ir = IrFile::default();
        let capture = ir.add_expr(IrExpr::GetValue(0));
        ir.set_source_line(capture, 10);
        let direct_lambda = add_lambda_literal(&mut ir, 10, vec![capture]);
        let direct_binding = add_binding(&mut ir, 1, direct_lambda, true);

        let nested_lambda = add_lambda_literal(&mut ir, 20, Vec::new());
        let pair = add_pair_new(&mut ir, nested_lambda);
        let nested_binding = add_binding(&mut ir, 2, pair, true);

        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inline_block = ir.add_expr(IrExpr::Block {
            stmts: vec![direct_binding, nested_binding, marker],
            value: Some(body),
        });
        ir.set_source_line(inline_block, 42);
        ir.external_inline_expansions.insert(inline_block);

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(direct_lambda), Some(42));
        assert_eq!(ir.source_line(capture), Some(42));
        assert_eq!(ir.source_line(nested_lambda), Some(42));
    }

    #[test]
    fn stops_at_inlined_callee_body_without_inheriting_outer_call() {
        let mut ir = IrFile::default();
        let callee_lambda = add_lambda_literal(&mut ir, 18, Vec::new());
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let inlined = ir.add_expr(IrExpr::Block {
            stmts: vec![marker],
            value: Some(callee_lambda),
        });
        ir.set_source_line(inlined, 16);
        ir.fir_origins.insert(
            inlined,
            IrNodeOrigin::Synthetic {
                cause: OriginId::from_raw(0),
                kind: SyntheticOriginKind::InlinedCall,
            },
        );
        let outer_call = add_invoke(&mut ir, vec![inlined], 15);
        ir.set_source_line(outer_call, 15);

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(callee_lambda), Some(18));
    }

    #[test]
    fn stops_at_omitted_inline_default() {
        let mut ir = IrFile::default();
        let default_lambda = add_lambda_literal(&mut ir, 3, Vec::new());
        let default_binding = add_binding(&mut ir, 1, default_lambda, true);
        ir.set_statement_line(default_binding, 3);
        ir.set_debug_local_provenance(
            default_binding,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DefaultedValue, 1),
        );
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inline_block = ir.add_expr(IrExpr::Block {
            stmts: vec![default_binding, marker],
            value: Some(body),
        });
        ir.set_source_line(inline_block, 12);
        ir.external_inline_expansions.insert(inline_block);

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(default_lambda), Some(3));
    }

    #[test]
    fn patches_two_layer_inline_wrapper_to_outer_call_line() {
        let mut ir = IrFile::default();
        let lambda = add_lambda_literal(&mut ir, 10, Vec::new());
        let inner_binding = add_binding(&mut ir, 1, lambda, true);
        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inner = ir.add_expr(IrExpr::Block {
            stmts: vec![inner_binding, marker],
            value: Some(body),
        });
        let dummy_operand = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
        let outer_binding = add_binding(&mut ir, 2, dummy_operand, true);
        let outer = ir.add_expr(IrExpr::Block {
            stmts: vec![outer_binding],
            value: Some(inner),
        });
        ir.set_source_line(outer, 55);
        ir.fir_origins.insert(
            outer,
            IrNodeOrigin::Synthetic {
                cause: OriginId::from_raw(0),
                kind: SyntheticOriginKind::InlinedCall,
            },
        );

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(lambda), Some(55));
    }

    #[test]
    fn operand_bound_call_patches_and_standalone_constructor_stops_past_ctor() {
        let mut ir = IrFile::default();
        let arg_lambda = add_lambda_literal(&mut ir, 14, Vec::new());
        let arg_binding = add_binding(&mut ir, 1, arg_lambda, true);
        let read = ir.add_expr(IrExpr::GetValue(1));
        let call = add_invoke(&mut ir, vec![read], 12);
        let call_block = ir.add_expr(IrExpr::Block {
            stmts: vec![arg_binding],
            value: Some(call),
        });

        let ctor_lambda = add_lambda_literal(&mut ir, 26, Vec::new());
        let pair_binding = add_binding(&mut ir, 2, ctor_lambda, true);
        let read_pair = ir.add_expr(IrExpr::GetValue(2));
        let pair_ctor = add_pair_new(&mut ir, read_pair);
        let ctor_block = ir.add_expr(IrExpr::Block {
            stmts: vec![pair_binding],
            value: Some(pair_ctor),
        });
        ir.set_source_line(ctor_block, 24);

        let wrapped_lambda = add_lambda_literal(&mut ir, 36, Vec::new());
        let wrapped_binding = add_binding(&mut ir, 3, wrapped_lambda, true);
        let read_wrapped = ir.add_expr(IrExpr::GetValue(3));
        let wrapped_pair = add_pair_new(&mut ir, read_wrapped);
        let wrapped_ctor_block = ir.add_expr(IrExpr::Block {
            stmts: vec![wrapped_binding],
            value: Some(wrapped_pair),
        });
        let outer_call = add_invoke(&mut ir, vec![wrapped_ctor_block], 30);

        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call_block, ctor_block, outer_call],
            value: None,
        });
        let _ = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, body, Ty::Unit));

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(arg_lambda), Some(12));
        assert_eq!(ir.source_line(ctor_lambda), Some(26));
        assert_eq!(ir.source_line(wrapped_lambda), Some(30));
    }

    #[test]
    fn stops_at_non_operand_local_variable() {
        let mut ir = IrFile::default();
        let lambda = add_lambda_literal(&mut ir, 48, Vec::new());
        let local_var = add_binding(&mut ir, 1, lambda, false);
        let read_local = ir.add_expr(IrExpr::GetValue(1));
        let call = add_invoke(&mut ir, vec![read_local], 50);
        let _block = ir.add_expr(IrExpr::Block {
            stmts: vec![local_var],
            value: Some(call),
        });

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(lambda), Some(48));
    }

    #[test]
    fn patches_tailrec_step_operand_binding_to_step_statement_line() {
        let mut ir = IrFile::default();
        let lambda = add_lambda_literal(&mut ir, 35, Vec::new());
        let param_binding = add_binding(&mut ir, 1, lambda, true);
        ir.set_statement_line(param_binding, 33);
        let read_param = ir.add_expr(IrExpr::GetValue(1));
        let set_param = ir.add_expr(IrExpr::SetValue {
            var: 0,
            value: read_param,
        });
        let cont = ir.add_expr(IrExpr::Continue {
            label: Some("tailrec".into()),
        });
        let _step = ir.add_expr(IrExpr::Block {
            stmts: vec![param_binding, set_param, cont],
            value: None,
        });

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(lambda), Some(33));
    }

    #[test]
    fn patches_unnamed_value_temporary_wrapper_only_when_sharing_old_line() {
        let mut ir = IrFile::default();
        let lambda = add_lambda_literal(&mut ir, 10, Vec::new());
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            lambda,
            Ty::obj("kotlin/Any"),
        ));
        ir.set_source_line(coercion, 10);
        let temp = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::obj("kotlin/Any"),
            init: Some(coercion),
            named: false,
        });
        ir.call_operand_bindings.insert(temp);
        ir.set_source_line(temp, 10);

        let wrapped = add_lambda_literal(&mut ir, 20, Vec::new());
        let pair = add_pair_new(&mut ir, wrapped);
        ir.set_source_line(pair, 19);
        let pair_temp = ir.add_expr(IrExpr::Variable {
            index: 2,
            ty: Ty::obj("kotlin/Pair"),
            init: Some(pair),
            named: false,
        });
        ir.call_operand_bindings.insert(pair_temp);
        ir.set_source_line(pair_temp, 19);

        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inline_block = ir.add_expr(IrExpr::Block {
            stmts: vec![temp, pair_temp, marker],
            value: Some(body),
        });
        ir.set_source_line(inline_block, 12);
        ir.external_inline_expansions.insert(inline_block);

        patch(
            &mut ir,
            &PropertyRealizations::default(),
            &LambdaMethods::default(),
        );

        assert_eq!(ir.source_line(lambda), Some(12));
        assert_eq!(ir.source_line(coercion), Some(12));
        assert_eq!(ir.source_line(temp), Some(12));
        assert_eq!(ir.source_line(wrapped), Some(12));
        assert_eq!(ir.source_line(pair), Some(19));
        assert_eq!(ir.source_line(pair_temp), Some(19));
    }

    #[test]
    fn patches_realized_class_mode_singleton_and_capturing_sites() {
        let mut ir = IrFile::default();
        let singleton_invoke = ir.add_fun(IrFunction {
            name: "invoke".into(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.function_position_mut(singleton_invoke).decl_line = Some(7);
        let singleton_site = ir.add_expr(IrExpr::ExternalStaticInstance {
            owner: type_name("C$inlineFun$1"),
            ty: type_name("C$inlineFun$1"),
            field: "INSTANCE".into(),
        });
        ir.set_source_line(singleton_site, 7);
        let singleton_temp = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::obj("kotlin/jvm/functions/Function0"),
            init: Some(singleton_site),
            named: false,
        });
        ir.call_operand_bindings.insert(singleton_temp);
        ir.set_source_line(singleton_temp, 7);

        let capturing_invoke = ir.add_fun(IrFunction {
            name: "invoke".into(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.function_position_mut(capturing_invoke).decl_line = Some(20);
        let capture = ir.add_expr(IrExpr::GetValue(0));
        ir.set_source_line(capture, 20);
        let capturing_site = ir.add_expr(IrExpr::New {
            internal: type_name("C$inlineFun$2"),
            args: vec![capture],
            ctor_params: Some(vec![Ty::Int]),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        ir.set_source_line(capturing_site, 20);
        let capturing_temp = ir.add_expr(IrExpr::Variable {
            index: 2,
            ty: Ty::obj("kotlin/jvm/functions/Function0"),
            init: Some(capturing_site),
            named: false,
        });
        ir.call_operand_bindings.insert(capturing_temp);
        ir.set_source_line(capturing_temp, 20);

        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inline_block = ir.add_expr(IrExpr::Block {
            stmts: vec![singleton_temp, capturing_temp, marker],
            value: Some(body),
        });
        ir.set_source_line(inline_block, 25);
        ir.external_inline_expansions.insert(inline_block);

        let methods = LambdaMethods::for_test_literal_sites([
            RealizedLambdaLiteralSite {
                node: singleton_site,
                class_invoke: Some(singleton_invoke),
            },
            RealizedLambdaLiteralSite {
                node: capturing_site,
                class_invoke: Some(capturing_invoke),
            },
        ]);
        patch(&mut ir, &PropertyRealizations::default(), &methods);

        assert_eq!(ir.source_line(singleton_site), Some(25));
        assert_eq!(ir.source_line(singleton_temp), Some(25));
        assert_eq!(ir.function_position(singleton_invoke).decl_line, Some(25));
        assert_eq!(ir.source_line(capturing_site), Some(25));
        assert_eq!(ir.source_line(capture), Some(25));
        assert_eq!(ir.source_line(capturing_temp), Some(25));
        assert_eq!(ir.function_position(capturing_invoke).decl_line, Some(25));
    }

    #[test]
    fn stops_at_omitted_inline_default_in_same_module_inline_frame() {
        let mut ir = IrFile::default();
        let default_lambda = add_lambda_literal(&mut ir, 21, Vec::new());
        let default_lambda_binding = add_binding(&mut ir, 1, default_lambda, true);
        ir.set_debug_local_provenance(
            default_lambda_binding,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DefaultedValue, 1),
        );

        let realized_invoke = ir.add_fun(IrFunction {
            name: "invoke".into(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.function_position_mut(realized_invoke).decl_line = Some(21);
        let capture = ir.add_expr(IrExpr::GetValue(0));
        ir.set_source_line(capture, 21);
        let realized_site = ir.add_expr(IrExpr::New {
            internal: type_name("Holder$recordInline$1"),
            args: vec![capture],
            ctor_params: Some(vec![Ty::Int]),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        ir.set_source_line(realized_site, 21);
        let realized_binding = add_binding(&mut ir, 2, realized_site, true);
        ir.set_debug_local_provenance(
            realized_binding,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::DefaultedValue, 1),
        );

        let marker = ir.add_expr(IrExpr::InlineFrameMarker);
        let body = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let inline_block = ir.add_expr(IrExpr::Block {
            stmts: vec![default_lambda_binding, realized_binding, marker],
            value: Some(body),
        });
        ir.set_source_line(inline_block, 87);

        let methods = LambdaMethods::for_test_literal_sites([RealizedLambdaLiteralSite {
            node: realized_site,
            class_invoke: Some(realized_invoke),
        }]);
        patch(&mut ir, &PropertyRealizations::default(), &methods);

        assert_eq!(ir.source_line(default_lambda), Some(21));
        assert_eq!(ir.source_line(realized_site), Some(21));
        assert_eq!(ir.source_line(capture), Some(21));
        assert_eq!(ir.function_position(realized_invoke).decl_line, Some(21));
    }
}
