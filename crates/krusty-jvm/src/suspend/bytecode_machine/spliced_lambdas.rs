//! The bodies a suspend lambda's inline calls place.
//!
//! A suspend lambda every inline call splices is never invoked: each call places its value-form
//! body (`IrExpr::Lambda::inline_body`) where the inline function invokes it. kotlinc writes that
//! body as it writes a suspend function's for inlining: each suspension point between its markers,
//! passing a fake continuation, which the method the body lands in replaces with its own before
//! its coroutine transformer builds the machine over it. A body placed in a suspend function's own frame belongs to
//! that function's machine instead, which collects its points itself.

use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, FunId, InlineLambdaPlacement, IrExpr, IrFile};

use super::super::append_continuation;
use super::super::cps::TransformedSuspension;
use super::super::lambda_placement::recorded_placement;
use super::{owned_suspensions, Route, Subject};

/// The suspension points of a suspend lambda's placed bodies.
#[derive(Default)]
struct PlacedSuspensions {
    suspensions: Vec<TransformedSuspension>,
    /// The continuation each point passes, written as a fake one.
    continuations: Vec<ExprId>,
    changed_emitted_values: bool,
}

/// Give the placed bodies of each suspend lambda in `fids` whose machine the transformer took, and
/// whose every value an inline call splices, their suspension points, and add them to the lambda's
/// machine. This runs once every function is lowered: lowering a function that holds such a value
/// gives its body nodes of its own, the placed body's among them. `false` when a call could not
/// be given its continuation, or a value's placement was never decided.
pub(in crate::suspend) fn place_bodies(
    fids: &[u32],
    ir: &mut IrFile,
    mut route: Route<'_, '_, '_>,
) -> bool {
    let mut index = None;
    for &fid in fids {
        if route.machines.transformed(fid).is_none() {
            continue;
        }
        let values = index.get_or_insert_with(|| {
            PlacementValues::collect(ir, |function| {
                route.machines.transformed(function).is_some()
            })
        });
        let Some(nodes) = values.by_function.get(&fid) else {
            continue;
        };
        if !crate::lambda_classes::values_are_spliced(ir, nodes) {
            continue;
        }
        let Some(placed) =
            placed_suspensions(ir, fid, nodes, &values.exposed_templates, &mut route)
        else {
            return false;
        };
        // Child uniquing replaces the template root in place. If that same root is also an
        // ordinary emitted value, its new descendants can change the next function's sites.
        if placed.changed_emitted_values {
            index = None;
        }
        route
            .machines
            .add_placed_suspensions(fid, placed.suspensions, placed.continuations);
    }
    true
}

/// The current emitted values of implementations with a possible placed suspend body.
#[derive(Default)]
struct PlacementValues {
    by_function: HashMap<FunId, Vec<ExprId>>,
    exposed_templates: HashSet<ExprId>,
}

impl PlacementValues {
    fn collect(ir: &IrFile, transformed: impl Fn(FunId) -> bool) -> Self {
        let mut implementations = HashSet::default();
        let mut templates = HashSet::default();
        for expression in &ir.exprs {
            if let IrExpr::Lambda {
                impl_fn,
                inline_body: Some(body),
                ..
            } = *expression
            {
                if transformed(impl_fn) {
                    implementations.insert(impl_fn);
                    templates.insert(body);
                }
            }
        }
        let mut values = Self::default();
        if implementations.is_empty() {
            return values;
        }
        crate::lambda_classes::visit_emitted_values(ir, true, |node| {
            if templates.contains(&node) {
                values.exposed_templates.insert(node);
            }
            if let IrExpr::Lambda { impl_fn, .. } = *ir.expr(node) {
                if implementations.contains(&impl_fn) {
                    values.by_function.entry(impl_fn).or_default().push(node);
                }
            }
        });
        for nodes in values.by_function.values_mut() {
            nodes.sort_unstable();
            nodes.dedup();
        }
        values
    }
}

/// Give each placed body of `fid`'s lambda values `values` the CPS form of its suspension points,
/// which pass a fake continuation, and return the points. `None` when a call could not be given
/// its continuation, or a value's placement was never decided.
fn placed_suspensions(
    ir: &mut IrFile,
    fid: u32,
    values: &[ExprId],
    exposed_templates: &HashSet<ExprId>,
    route: &mut Route<'_, '_, '_>,
) -> Option<PlacedSuspensions> {
    let mut placed = PlacedSuspensions::default();
    for &value in values {
        let IrExpr::Lambda {
            inline_body: Some(body),
            ..
        } = *ir.expr(value)
        else {
            continue;
        };
        // Only a body an object's method runs is placed here: the caller's machine takes one its
        // frame runs, and nothing runs an unused one. A value no emitted call bound was never
        // decided, so its body has no known frame.
        match recorded_placement(ir, value)? {
            InlineLambdaPlacement::Retained => {}
            InlineLambdaPlacement::Invoked | InlineLambdaPlacement::Unused => continue,
        }
        let suspensions = owned_suspensions(ir, fid, body, route, Subject::NamedFunction)?;
        placed.changed_emitted_values |= exposed_templates.contains(&body);
        for suspension in &suspensions {
            if ir.is_unintercepted_suspension(suspension.call) {
                continue;
            }
            let continuation = ir.add_expr(IrExpr::CurrentContinuation);
            if let Some(line) = ir.dispatch_line(suspension.call) {
                ir.set_source_line(continuation, line);
            }
            if !append_continuation(
                ir,
                suspension.call,
                continuation,
                route.outputs.default_call_operands,
            ) {
                return None;
            }
            placed.continuations.push(continuation);
        }
        placed.suspensions.extend(suspensions);
    }
    Some(placed)
}

/// Whether `value` is a suspend lambda whose body an inline call places in an object it constructs,
/// not in the frame of the function the lambda is written in.
pub(super) fn placed_in_an_object(ir: &IrFile, value: ExprId) -> bool {
    recorded_placement(ir, value) == Some(InlineLambdaPlacement::Retained)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrConst, IrFunction};
    use krusty::types::Ty;

    #[test]
    fn placement_values_keep_other_reachable_values_and_detect_shared_templates() {
        let mut ir = IrFile::default();
        let template = ir.add_expr(IrExpr::Const(IrConst::Null));
        let mut lambda = |inline_body| {
            ir.add_expr(IrExpr::Lambda {
                impl_fn: 1,
                arity: 0,
                captures: Vec::new(),
                sam: None,
                inline_body,
            })
        };
        let placed = lambda(Some(template));
        let other_value = lambda(None);
        let _unreachable = lambda(Some(template));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![placed, other_value, template],
            value: None,
        });
        ir.functions.push(IrFunction {
            name: "root".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let values = PlacementValues::collect(&ir, |function| function == 1);
        assert_eq!(values.by_function[&1], [placed, other_value]);
        assert_eq!(values.exposed_templates, [template].into_iter().collect());
    }
}
