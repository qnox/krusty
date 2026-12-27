//! The cache kotlinc's `ComposerLambdaMemoization` gives a lambda a composable call passes to a
//! parameter that is not composable: the lambda is created inside the group of its function and
//! kept in the composition, recreated only when a value it captures changed.
//!
//! ```text
//! sourceInformationMarkerStart($composer, key, "CC(remember):File.kt#hash")
//! val tmp = $composer.cache(invalid, { lambda })
//! sourceInformationMarkerEnd($composer)
//! tmp
//! ```
//!
//! `invalid` is `false` for a lambda that captures nothing, else `or` of the comparison of each
//! value it captures in the function's `$dirty`: `$dirty and 0b1110 == 0b0100` for the first
//! parameter. The calculation is a lambda of its own that returns the written one, so the written
//! lambda is the first lambda lifted from it.

use super::{
    and_constant, bits_for_slot, int_comparison, next_value_slot, runtime, Slots, DIFFERENT,
    SLOTS_PER_INT, SLOT_MASK,
};
use crate::ir::{ExprId, IrBinOp, IrCheckedSubstitution, IrConst, IrExpr, IrFile};
use crate::plugins::compose::runtime::ComposeRuntime;
use crate::plugins::compose::source_facts::{CachedLambda, RestartableFunction};

pub(super) fn cache(
    ir: &mut IrFile,
    runtime: &ComposeRuntime,
    slots: Slots,
    function: &RestartableFunction,
    cached: &CachedLambda,
) {
    let IrExpr::Lambda {
        impl_fn,
        arity,
        captures,
        inline_body,
        ..
    } = ir.exprs[cached.lambda as usize].clone()
    else {
        unreachable!("a cached lambda is a lambda");
    };
    let value = ir
        .logical_type(cached.lambda)
        .expect("a lambda argument has a type");
    let wrapper = ir.wrap_source_lambda(impl_fn, captures.len(), value);
    // The written lambda moves into the wrapper and captures the wrapper's own values, which are
    // what the written one captured where the call is.
    let own_values = captures
        .iter()
        .enumerate()
        .map(|(ordinal, &capture)| (capture, ir.add_expr(IrExpr::GetValue(ordinal as u32))))
        .collect::<Vec<_>>();
    let written = crate::ir::relocate_with_operands(ir, cached.lambda, |child| {
        own_values
            .iter()
            .find(|(capture, _)| *capture == child)
            .map_or(child, |&(_, own)| own)
    });
    let (template, _) = crate::ir::clone_expression_dag(ir, written);
    let result = ir.add_expr(IrExpr::Return(Some(written)));
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![result],
        value: None,
    });
    ir.functions[wrapper as usize].body = Some(body);
    let inline = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: Some(template),
    });
    ir.set_logical_type(inline, value);
    ir.record_lambda_exit(inline);
    ir.set_logical_type(template, value);
    let calculation = ir.add_expr(IrExpr::Lambda {
        impl_fn: wrapper,
        arity: 0,
        captures,
        sam: None,
        inline_body: Some(inline),
    });
    ir.set_logical_type(calculation, crate::types::Ty::fun(Vec::new(), value));
    ir.copy_position(written, calculation);
    let _ = (inline_body, arity);
    let invalid = invalid(ir, slots, cached);
    let composer = ir.add_expr(IrExpr::GetValue(slots.composer));
    let composer_value = composer;
    for built in [composer_value, invalid] {
        ir.mark_positionless(built);
    }
    let cache = runtime::call(
        ir,
        &runtime.cache,
        Some(composer),
        vec![invalid, calculation],
    );
    if let IrExpr::Call { callee, .. } = &mut ir.exprs[cache as usize] {
        if let crate::ir::Callee::External { substitutions, .. } = &mut **callee {
            *substitutions = vec![IrCheckedSubstitution {
                parameter: crate::fir::FirTypeParameterRef::External {
                    callable: runtime.cache.target,
                    ordinal: 0,
                },
                reified: false,
                value,
                reified_runtime: value,
                additional_bounds: Vec::new(),
            }];
        }
    }
    ir.set_logical_type(cache, value);
    ir.copy_position(written, cache);
    if function.source_information.is_none() {
        ir.exprs[cached.lambda as usize] = IrExpr::Block {
            stmts: Vec::new(),
            value: Some(cache),
        };
        ir.set_logical_type(cached.lambda, value);
        return;
    }
    let key = function
        .key
        .wrapping_mul(31)
        .wrapping_add(cached.offsets.0)
        .wrapping_mul(31)
        .wrapping_add(cached.offsets.1);
    let temporary = next_value_slot(ir, function.function).max(slots.composer + slots.generated());
    let start_composer = ir.add_expr(IrExpr::GetValue(slots.composer));
    let start_key = ir.add_expr(IrExpr::Const(IrConst::Int(key)));
    let start_text = ir.add_expr(IrExpr::Const(IrConst::String(
        cached.information.as_str().into(),
    )));
    for built in [start_composer, start_key, start_text] {
        ir.mark_positionless(built);
    }
    let start = runtime::call(
        ir,
        &runtime.source_information_marker_start,
        None,
        vec![start_composer, start_key, start_text],
    );
    ir.copy_position(written, start);
    let variable = ir.add_expr(IrExpr::Variable {
        index: temporary,
        ty: value,
        init: Some(cache),
        named: false,
    });
    let end_composer = ir.add_expr(IrExpr::GetValue(slots.composer));
    ir.mark_positionless(end_composer);
    let end = runtime::call(
        ir,
        &runtime.source_information_marker_end,
        None,
        vec![end_composer],
    );
    ir.copy_position(written, end);
    let read = ir.add_expr(IrExpr::GetValue(temporary));
    ir.exprs[cached.lambda as usize] = IrExpr::Block {
        stmts: vec![start, variable, end],
        value: Some(read),
    };
    ir.set_logical_type(cached.lambda, value);
}

/// Whether a value the lambda captures changed: `false` when it captures none.
fn invalid(ir: &mut IrFile, slots: Slots, cached: &CachedLambda) -> ExprId {
    let mut combined = None;
    for &parameter in &cached.captures {
        let int = parameter / SLOTS_PER_INT as u32;
        let slot = parameter % SLOTS_PER_INT as u32;
        let dirty = slots
            .dirty_int(int)
            .expect("a function that captures a parameter reads it");
        let state = and_constant(ir, dirty, bits_for_slot(SLOT_MASK, slot));
        let changed = int_comparison(ir, IrBinOp::Eq, state, bits_for_slot(DIFFERENT, slot));
        combined = Some(match combined {
            None => changed,
            Some(left) => {
                ir.add_arithmetic(IrBinOp::BitOr, left, changed, crate::types::Ty::Boolean)
            }
        });
    }
    combined.unwrap_or_else(|| ir.add_expr(IrExpr::Const(IrConst::Boolean(false))))
}
