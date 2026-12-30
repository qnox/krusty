//! The statement normalizations a common-IR state machine runs on a suspend body before splitting
//! it at its suspension points, as the JVM's coroutine lowering runs them on its own bodies.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{ExprId, IrConst, IrExpr, IrFile, IrTypeParameter};
use crate::types::Ty;

use super::block_splicing::splice_cps_statements;
use super::control_flow::stmt_diverges;
use super::statement_normalization::demote_block_value_to_statement;
use super::{
    desugar_suspending_handlers, desugar_value_try, desugar_value_when, function_value_types,
    hoist_suspensions, normalize_statement_try_results, CoroutineRepresentation, SuspensionTyping,
};

/// Continuation fields already have a physical storage default. A field holding a generic
/// callee's result uses the erasure of the callee's own formals, which the caller does not declare.
struct FrameRepresentation {
    /// The declarations the machine class owns: every other type parameter a callee's result
    /// names is the callee's, or another unit's, and reads as its bound.
    owned: Vec<String>,
}

impl CoroutineRepresentation for FrameRepresentation {
    fn temporary_initializer(&self, _: &Ty) -> Option<IrConst> {
        None
    }

    fn keeps_direct_suspending_initializer(&self) -> bool {
        false
    }

    fn suspension_result(&self, declared: Ty, callee_formals: &[IrTypeParameter]) -> Ty {
        let mut named = Vec::new();
        crate::ir::type_reflection::type_parameters_named_by(declared, &mut named);
        // Each foreign parameter reads as its representative upper bound: the callee's declared
        // one, else the bound the occurrence carries.
        let erasures = named
            .into_iter()
            .filter_map(|name| {
                let formal = callee_formals
                    .iter()
                    .find(|formal| formal.semantic_name == name);
                if formal.is_none() && self.owned.iter().any(|owned| owned == name) {
                    return None;
                }
                let bound = formal.map_or_else(
                    || declared.type_parameter_occurrence_bound(name),
                    |formal| Some(formal.upper_bound()),
                )?;
                Some((name.to_string(), bound))
            })
            .collect::<HashMap<_, _>>();
        let formals = erasures.keys().cloned().collect::<Vec<_>>();
        crate::types::ty_subst_formals(declared, &formals, &erasures)
    }
}

/// Move every suspension of `function`'s `body` to a statement boundary: a value block's
/// statements into its consumer's statement list, a nested suspension into a preceding temporary,
/// and a suspending value `try` or `when` into statements of its own. `function_result` is the
/// function's declared (pre-CPS) result.
pub(super) fn normalize(
    ir: &mut IrFile,
    function: u32,
    body: ExprId,
    function_result: Ty,
    suspend_functions: &HashSet<u32>,
    owned_type_parameters: &[IrTypeParameter],
) {
    splice_cps_statements(ir, body);
    super::statement_normalization::unwrap_diverging_assignments(ir, body);
    demote_unobserved_tail(ir, body, &function_result);
    // Every function's declared result, before the continuation pass gave a suspend one `Any?`.
    let orig_rets = (0..ir.functions.len() as u32)
        .map(|callee| {
            ir.suspend_declared_sigs
                .get(&callee)
                .map_or(ir.functions[callee as usize].ret, |(_, result)| *result)
        })
        .collect::<Vec<_>>();
    let representation = FrameRepresentation {
        owned: owned_type_parameters
            .iter()
            .map(|parameter| parameter.semantic_name.clone())
            .collect(),
    };
    let typing = SuspensionTyping {
        orig_rets: &orig_rets,
        representation: &representation,
    };
    let mut value_types = function_value_types(ir, function, body);
    hoist_suspensions(ir, body, suspend_functions, &typing, &mut value_types);
    desugar_value_try(
        ir,
        &representation,
        body,
        suspend_functions,
        &function_result,
    );
    desugar_value_when(
        ir,
        &representation,
        body,
        suspend_functions,
        &function_result,
    );
    normalize_statement_try_results(ir, body, true);
    desugar_suspending_handlers(
        ir,
        &representation,
        body,
        suspend_functions,
        &function_result,
    );
    super::statement_normalization::unwrap_statement_block_coercions(ir, body, false);
}

/// A body's terminal `when` or `try` that always returns or throws completes the function by
/// itself, and so does a tail typed `Nothing` (a `try` around a loop that never ends) and any tail
/// value of a function that returns `Nothing`, whose value no one observes. Each is the last
/// statement of the body and is normalized like any other: its branches' suspensions are hoisted
/// and its arms are split at the suspension points.
fn demote_unobserved_tail(ir: &mut IrFile, body: ExprId, function_result: &Ty) {
    let IrExpr::Block {
        value: Some(value), ..
    } = ir.exprs[body as usize]
    else {
        return;
    };
    if *function_result == Ty::Nothing
        || stmt_diverges(ir, value)
        || ir.logical_type(value) == Some(Ty::Nothing)
    {
        demote_block_value_to_statement(ir, body);
    } else if matches!(ir.exprs[value as usize], IrExpr::BottomValue { .. }) {
        // A bottom value that falls through when discarded (a generic call whose type argument was
        // inferred as `Nothing`) can still complete, and as the tail its value is the function's
        // result: return it, so it is a statement of the body like any other.
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        let IrExpr::Block { mut stmts, .. } = ir.exprs[body as usize].clone() else {
            return;
        };
        stmts.push(returned);
        ir.exprs[body as usize] = IrExpr::Block { stmts, value: None };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{wk, TypeVariance};

    /// A body ending in a `try ... finally` that never completes (typed `Nothing`) is a statement
    /// block: its value is never produced, so the machine splits it like any other statement.
    #[test]
    fn a_nothing_typed_tail_is_demoted_to_a_statement() {
        let mut ir = IrFile::default();
        let attempt = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let cleanup = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let tail = ir.add_expr(IrExpr::Try {
            body: attempt,
            catches: Vec::new(),
            finally: Some(cleanup),
            result: Ty::Unit,
        });
        ir.set_logical_type(tail, Ty::Nothing);
        let body = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(tail),
        });
        demote_unobserved_tail(&mut ir, body, &Ty::Unit);
        assert!(matches!(
            &ir.exprs[body as usize],
            IrExpr::Block { stmts, value: None } if stmts == &[tail]
        ));
    }

    #[test]
    fn cps_normalization_keeps_a_nested_statement_tail_in_statement_position() {
        use crate::ir::{Callee, IrExpr, IrFunction};

        let mut ir = IrFile::default();
        let leaf = ir.add_fun(IrFunction {
            name: "leaf".to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let suspend = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: leaf,
                type_arguments: Box::new([]),
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let result = ir.add_expr(IrExpr::UnitInstance);
        let transfer = ir.add_expr(IrExpr::Return(Some(result)));
        let nested = ir.add_expr(IrExpr::Block {
            stmts: vec![suspend],
            value: Some(transfer),
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![nested],
            value: None,
        });
        let function = ir.add_fun(IrFunction {
            name: "resumeAfterNestedStatement".to_owned(),
            params: Vec::new(),
            ret: Ty::nullable(Ty::obj_name(wk::any())),
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        normalize(
            &mut ir,
            function,
            body,
            Ty::Unit,
            &HashSet::from_iter([leaf]),
            &[],
        );

        let IrExpr::Block { stmts, value } = ir.expr(body) else {
            panic!("CPS body remains a block");
        };
        assert_eq!(*value, None);
        assert_eq!(stmts.as_slice(), &[suspend, transfer]);
    }

    #[test]
    fn cps_block_splicing_preserves_a_nested_statement_and_an_explicit_operand_value() {
        use crate::ir::{IrExpr, IrWhenOrigin};

        let mut ir = IrFile::default();
        let effect = ir.add_expr(IrExpr::UnitInstance);
        let tail = ir.add_expr(IrExpr::UnitInstance);
        let nested = ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(tail),
        });
        let result = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
        let arm = ir.add_expr(IrExpr::Block {
            stmts: vec![nested],
            value: Some(result),
        });
        let statement_arm = ir.add_expr(IrExpr::Block {
            stmts: vec![arm],
            value: None,
        });
        let branch = ir.add_expr(IrExpr::When {
            branches: vec![(None, statement_arm)],
            origin: IrWhenOrigin::When,
        });
        let operand = ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(result),
        });
        let ret = ir.add_expr(IrExpr::Return(Some(operand)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![branch, ret],
            value: None,
        });

        splice_cps_statements(&mut ir, body);

        assert!(matches!(
            ir.expr(statement_arm),
            IrExpr::Block { stmts, value: None } if stmts == &[effect, tail, result]
        ));
        assert!(matches!(
            ir.expr(body),
            IrExpr::Block { stmts, value: None }
                if stmts.len() == 3 && stmts[0] == branch && stmts[1] == effect
                    && matches!(ir.expr(stmts[2]), IrExpr::Return(Some(value)) if *value == result)
        ));
    }

    fn formal(semantic_name: &str, bounds: Vec<(Ty, bool)>) -> IrTypeParameter {
        let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
        IrTypeParameter {
            name: "T".to_string(),
            semantic_name: semantic_name.to_string(),
            bounds,
            variance: TypeVariance::Invariant,
            reified: false,
            captured_from_enclosing: false,
            erased_upper_bound,
        }
    }

    /// `suspend fun <T> f(): T` called from a caller that does not declare `T`: the caller's
    /// temporary holds the callee's result at `T`'s bound, nullable as the bound is.
    #[test]
    fn a_generic_callee_result_reads_as_its_formal_bounds_in_the_caller() {
        let any = Ty::nullable(Ty::obj_name(wk::any()));
        let unbounded = formal("callee:T", Vec::new());
        assert_eq!(
            FrameRepresentation { owned: Vec::new() }
                .suspension_result(unbounded.ty(), std::slice::from_ref(&unbounded)),
            any
        );
        let bounded = formal("callee:N", vec![(Ty::obj_name(wk::char_sequence()), false)]);
        let list = Ty::obj_args_name(wk::iterable(), &[bounded.ty()]);
        assert_eq!(
            FrameRepresentation { owned: Vec::new() }
                .suspension_result(list, std::slice::from_ref(&bounded)),
            Ty::obj_args_name(wk::iterable(), &[Ty::obj_name(wk::char_sequence())])
        );
        // A type parameter the machine owns stays as written.
        let caller = formal("caller:R", Vec::new());
        let owning = FrameRepresentation {
            owned: vec!["caller:R".to_string()],
        };
        assert_eq!(
            owning.suspension_result(caller.ty(), std::slice::from_ref(&unbounded)),
            caller.ty()
        );
    }

    /// A callee of another unit has no formals to read: every parameter its result names that the
    /// machine does not own is still not the caller's, and reads as its bound.
    #[test]
    fn a_result_naming_a_parameter_the_machine_does_not_own_reads_as_its_bound() {
        let any = Ty::nullable(Ty::obj_name(wk::any()));
        let foreign = formal("other:T", Vec::new());
        let owned = formal("caller:R", Vec::new());
        let result = Ty::obj_args_name(wk::iterable(), &[foreign.ty()]);
        let representation = FrameRepresentation {
            owned: vec!["caller:R".to_string()],
        };
        assert_eq!(
            representation.suspension_result(result, &[]),
            Ty::obj_args_name(wk::iterable(), &[any])
        );
        assert_eq!(
            representation.suspension_result(owned.ty(), &[]),
            owned.ty()
        );
    }
}
