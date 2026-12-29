use super::*;

#[test]
fn same_file_call_marks_only_inserted_boundary_coercions_for_retarget() {
    let ir = lower_single_source_with_jvm_stdlib(
        "fun <T> identity(value: T): T = value\n\
         inline fun <reified T> forwardSmartCast(value: Any): T? =\n\
             if (value is T) identity<T>(value) else null\n\
         fun passInt(): Int = identity(1)\n",
        "SmartCastBoundary",
    );

    let forward_body = ir
        .functions
        .iter()
        .find(|function| function.name == "forwardSmartCast")
        .and_then(|function| function.body)
        .expect("forwardSmartCast body");
    let pass_int_body = ir
        .functions
        .iter()
        .find(|function| function.name == "passInt")
        .and_then(|function| function.body)
        .expect("passInt body");
    let identity_id = ir
        .functions
        .iter()
        .position(|function| function.name == "identity")
        .expect("identity function") as u32;

    let find_call_boundary = |root| {
        ir.declaration_argument_boundaries
            .iter()
            .find_map(|(&call, boundaries)| {
                let in_body = expression_subtree_contains(&ir, root, &|expr, node| {
                    expr == call
                        && matches!(
                            node,
                            IrExpr::Call { callee, .. }
                                if matches!(&**callee, Callee::Local { function, .. } if *function == identity_id)
                        )
                });
                in_body.then(|| boundaries[0])
            })
            .expect("call boundary recorded")
    };

    let smart_cast_boundary = find_call_boundary(forward_body);
    assert!(
        matches!(
            ir.expr(smart_cast_boundary.argument),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
        ),
        "smart cast to reified type parameter keeps its ImplicitCoercion"
    );
    assert!(
        !smart_cast_boundary.retarget_coercion,
        "semantic smart-cast ImplicitCoercion must not be marked as a retarget boundary coercion"
    );

    let scalar_boundary = find_call_boundary(pass_int_body);
    assert!(
        matches!(
            ir.expr(scalar_boundary.argument),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
        ),
        "scalar-to-reference argument inserts a boundary ImplicitCoercion"
    );
    assert!(
        scalar_boundary.retarget_coercion,
        "inserted SameFileInline boundary coercion must be marked for retarget"
    );
}
