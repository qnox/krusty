//! A checked coercion from a generic slot to its substituted value class (`c.a` read as `R<Int>`
//! from `R<R<Int>>`) unboxes the box that slot holds. When the coerced value is consumed by a
//! reference slot that boxes it again (`fun read(c: R<R<Int>>): Any? = c.a`), kotlinc coerces from
//! the slot's erased type straight to the consumer and emits neither call. The coercion is then an
//! identity over the box. A nullable generic slot (`shelf[0]` of a `Shelf<X?>`) is the same
//! identity: its null-safe unbox and null-safe box each keep `null` as it is.
//!
//! When nothing consumes the coerced value at all (`id(ic)` as a statement), kotlinc's codegen
//! discards the call's own result as it is: `PromisedValue.discard` pops the callee's erased
//! result type and never coerces it, so neither the `checkcast` to the box nor `unbox-impl` is
//! emitted. The coercion is then the call itself.
//!
//! When a nullable value class with a reference carrier (`Str?` from `Box<Str?>.x`, `List<Str?>[0]`)
//! is only compared against `null` (`== null`, `!= null`, `=== null`, `!== null`), kotlinc
//! checks the erased reference directly with `ifnull`/`ifnonnull`: a null-safe unbox (`UnboxNull`)
//! leaves `null` as `null` and a non-null box as non-null, so it is never materialized here.

use super::{erase, BoxOp, Under};
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrTypeOp};
use krusty::types::TypeName;

/// Drop every value-class conversion of a coercion kotlinc never materializes: an `unbox-impl`
/// its consumer boxes straight back, one of a value nothing consumes, and a null-safe unbox
/// of a value only compared against `null`.
pub(super) fn drop_unmaterialized(ops: &mut Vec<(ExprId, BoxOp)>, ir: &mut IrFile, under: &Under) {
    drop_carrier_coercions_over_boxes(ops, ir, under);
    drop_rebox_round_trips(ops, ir);
    drop_discarded_unboxes(ops, ir);
    drop_null_comparison_unboxes(ops, ir);
}

/// Bypass each coercion to a value class's carrier whose operand is boxed into that class. Such a
/// coercion came from a type parameter bounded by the class: the box is taken beneath it, so the
/// value above it is the box, which the carrier's `checkcast` would reject.
fn drop_carrier_coercions_over_boxes(ops: &[(ExprId, BoxOp)], ir: &mut IrFile, under: &Under) {
    let boxed: HashMap<ExprId, TypeName> = ops
        .iter()
        .filter_map(|&(operand, op)| match op {
            BoxOp::Box(value_class) | BoxOp::BoxNull(value_class) => Some((operand, value_class)),
            _ => None,
        })
        .collect();
    if boxed.is_empty() {
        return;
    }
    for coercion in 0..ir.exprs.len() as ExprId {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = ir.exprs[coercion as usize]
        else {
            continue;
        };
        let Some(carrier) = boxed
            .get(&arg)
            .and_then(|value_class| under.get(value_class))
        else {
            continue;
        };
        if type_operand.non_null() == erase(carrier, under).non_null() {
            bypass_coercion(ir, coercion, arg);
        }
    }
}

/// Drop each `unbox-impl` of a coercion's operand that the coercion's consumer immediately boxes
/// back into the same value class, together with that `box-impl`, and make the coercion the
/// operand itself: it no longer converts to the carrier it was retargeted to.
fn drop_rebox_round_trips(ops: &mut Vec<(ExprId, BoxOp)>, ir: &mut IrFile) {
    let unboxes: HashSet<(ExprId, BoxOp)> = ops
        .iter()
        .copied()
        .filter(|(_, op)| matches!(op, BoxOp::Unbox(_) | BoxOp::UnboxNull(_)))
        .collect();
    let uses = expression_use_counts(ir);
    let mut candidates = HashMap::<ExprId, Vec<(ExprId, BoxOp, BoxOp)>>::default();
    for &(coercion, op) in ops.iter() {
        if !uses.contains_key(&coercion) {
            continue;
        }
        let (BoxOp::Box(value_class) | BoxOp::BoxNull(value_class)) = op else {
            continue;
        };
        let Some((arg, through_cast)) = reboxed_operand(ir, &uses, coercion) else {
            continue;
        };
        // A generic result crosses the declaration's read and then the consumer's: the unbox may
        // sit on the coercion directly beneath, or on a producer beneath coercions only this chain
        // uses.
        let mut operand = arg;
        loop {
            let unboxes_null = unboxes.contains(&(operand, BoxOp::UnboxNull(value_class)));
            let unbox = match op {
                // A cast that kept no check boxes back whatever its operand unboxed, null included.
                BoxOp::Box(_) if through_cast && unboxes_null => BoxOp::UnboxNull(value_class),
                BoxOp::Box(_) => BoxOp::Unbox(value_class),
                BoxOp::BoxNull(_) if unboxes_null => BoxOp::UnboxNull(value_class),
                BoxOp::BoxNull(_) => BoxOp::Unbox(value_class),
                _ => unreachable!("guarded box operation"),
            };
            if unboxes.contains(&(operand, unbox)) {
                candidates
                    .entry(operand)
                    .or_default()
                    .push((coercion, op, unbox));
                break;
            }
            let Some(beneath) = sole_use_coercion_operand(ir, &uses, operand) else {
                break;
            };
            operand = beneath;
        }
    }

    let mut identities = HashSet::default();
    for (arg, coercions) in candidates {
        // A BoxOp belongs to the ExprId, not an individual consumer. Cancel it only if every use
        // of the operand is one of these round trips; otherwise the retained use still needs the
        // unbox even though one consumer boxes the value straight back.
        if uses.get(&arg).copied().unwrap_or_default() != coercions.len() {
            continue;
        }
        for (coercion, box_op, unbox_op) in coercions {
            identities.insert((coercion, box_op));
            identities.insert((arg, unbox_op));
            bypass_coercion(ir, coercion, arg);
        }
    }
    ops.retain(|operation| !identities.contains(operation));
}

/// The operand a coercion behind `boxed` reads through. A cast of a value already of the value
/// class realizes as such a coercion under a statement-less block: kotlinc leaves that box where
/// it is, so a consumer of the box sees neither the `checkcast` nor the pair of conversions.
/// The flag says the coercion stood behind such a cast.
fn reboxed_operand(
    ir: &IrFile,
    uses: &HashMap<ExprId, usize>,
    boxed: ExprId,
) -> Option<(ExprId, bool)> {
    let coercion = through_blocks(ir, uses, boxed);
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = ir.exprs[coercion as usize]
    else {
        return None;
    };
    Some((through_blocks(ir, uses, arg), coercion != boxed))
}

/// The expression a chain of statement-less blocks yields, each link having no other reader.
fn through_blocks(ir: &IrFile, uses: &HashMap<ExprId, usize>, mut id: ExprId) -> ExprId {
    while let IrExpr::Block {
        stmts,
        value: Some(value),
    } = &ir.exprs[id as usize]
    {
        if !stmts.is_empty() || uses.get(value).copied() != Some(1) {
            break;
        }
        id = *value;
    }
    id
}

/// The operand of `expression` when it is an implicit coercion nothing else reads.
fn sole_use_coercion_operand(
    ir: &IrFile,
    uses: &HashMap<ExprId, usize>,
    expression: ExprId,
) -> Option<ExprId> {
    match ir.exprs[expression as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if uses.get(&expression).copied().unwrap_or_default() == 1 => Some(arg),
        _ => None,
    }
}

/// Drop an `unbox-impl` only when every use of its operand is a discarded implicit coercion, and
/// make each such coercion its operand. BoxOps are attached to ExprIds, not use edges, so removing
/// one shared operand's operation when another coercion still consumes it would also remove the
/// retained conversion. The same physical operation can serve multiple discarded coercions.
fn drop_discarded_unboxes(ops: &mut Vec<(ExprId, BoxOp)>, ir: &mut IrFile) {
    let uses = expression_use_counts(ir);
    let discarded = discarded_coercions(ir, &uses);
    let removable_operands: HashSet<ExprId> = discarded
        .iter()
        .filter_map(|(&operand, coercions)| {
            // A suspend call of a value class hands its result over as the carrier or the box
            // already, so the coercion over it keeps the cast kotlinc emits before the pop.
            (!ir.value_class_suspend_calls.contains_key(&operand)
                && uses.get(&operand).copied().unwrap_or_default() == coercions.len())
            .then_some(operand)
        })
        .collect();
    ops.retain(|&(operand, op)| {
        !matches!(op, BoxOp::Unbox(_) | BoxOp::UnboxNull(_))
            || !removable_operands.contains(&operand)
    });
    for &operand in &removable_operands {
        for &coercion in &discarded[&operand] {
            bypass_coercion(ir, coercion, operand);
        }
    }
}

/// Drop a `BoxOp::UnboxNull` when every use of its operand is an implicit coercion whose sole
/// consumer is a comparison with `null`, and bypass each such coercion so the erased reference is
/// checked directly with `ifnull`/`ifnonnull`.
fn drop_null_comparison_unboxes(ops: &mut Vec<(ExprId, BoxOp)>, ir: &mut IrFile) {
    let unbox_nulls: HashSet<ExprId> = ops
        .iter()
        .filter_map(|&(operand, op)| matches!(op, BoxOp::UnboxNull(_)).then_some(operand))
        .collect();
    if unbox_nulls.is_empty() {
        return;
    }
    let uses = expression_use_counts(ir);
    let null_compared = null_compared_coercions(ir, &uses, &unbox_nulls);
    let removable_operands: HashSet<ExprId> = null_compared
        .iter()
        .filter_map(|(&operand, coercions)| {
            let direct = coercions
                .iter()
                .filter(|&&coercion| {
                    matches!(ir.expr(coercion), IrExpr::TypeOp { arg, .. } if *arg == operand)
                })
                .count();
            (uses.get(&operand).copied().unwrap_or_default() == direct).then_some(operand)
        })
        .collect();
    if removable_operands.is_empty() {
        return;
    }
    ops.retain(|&(operand, op)| {
        !matches!(op, BoxOp::UnboxNull(_)) || !removable_operands.contains(&operand)
    });
    for &operand in &removable_operands {
        for &coercion in &null_compared[&operand] {
            bypass_coercion(ir, coercion, operand);
        }
    }
}

/// Replace an unmaterialized implicit coercion with a transparent wrapper over its operand.
fn bypass_coercion(ir: &mut IrFile, coercion: ExprId, operand: ExprId) {
    ir.exprs[coercion as usize] = IrExpr::Block {
        stmts: vec![],
        value: Some(operand),
    };
    ir.take_physical_type(coercion);
}

/// Count references from declaration roots and reachable parents. Replacing an expression can
/// leave its old coercion in the arena without an emitted use of the operand.
fn expression_use_counts(ir: &IrFile) -> HashMap<ExprId, usize> {
    let mut uses = HashMap::default();
    // Bodies are roots held outside the expression graph. Count all target-emitted declaration
    // roots, not just function bodies: class initializers, statics, and constructor bodies can
    // share arena nodes with discarded statement paths too.
    for root in krusty::ir::emitted_body_roots(ir) {
        *uses.entry(root).or_default() += 1;
    }
    for (index, function) in ir.functions.iter().enumerate() {
        if ir.inline_only_fns.contains(&(index as u32)) {
            if let Some(root) = function.body {
                *uses.entry(root).or_default() += 1;
            }
        }
    }
    // Default expressions are separate entry roots rather than structural bodies.
    for info in ir
        .function_facts
        .iter()
        .filter_map(|(_, facts)| facts.params.as_ref())
    {
        for root in info.defaults.iter().flatten().flatten() {
            *uses.entry(*root).or_default() += 1;
        }
    }
    for root in ir.class_ctor_default_roots() {
        *uses.entry(root).or_default() += 1;
    }
    for plan in &ir.local_delegate_plans {
        *uses.entry(plan.getter.body).or_default() += 1;
        if let Some(setter) = &plan.setter {
            *uses.entry(setter.body).or_default() += 1;
        }
    }
    for class in &ir.classes {
        // The structural root inventory attaches `init_body` to a primary constructor when one
        // exists. Without one, JVM constructor emission still owns the initializer and superclass
        // argument expressions directly.
        if !class.has_primary_ctor {
            if let Some(root) = class.init_body {
                *uses.entry(root).or_default() += 1;
            }
            for root in class.super_arg_prelude.iter().chain(&class.super_args) {
                *uses.entry(*root).or_default() += 1;
            }
        }
        if let Some(root) = ir.companion_clinit_body(class.fq_name) {
            *uses.entry(root).or_default() += 1;
        }
        for entry in &class.enum_entries {
            for root in entry.argument_prelude.iter().chain(&entry.args) {
                *uses.entry(*root).or_default() += 1;
            }
        }
        for constructor in &class.secondary_ctors {
            for root in constructor.defaults.iter().flatten() {
                *uses.entry(*root).or_default() += 1;
            }
        }
    }
    let mut pending: Vec<_> = uses.keys().copied().collect();
    while let Some(parent) = pending.pop() {
        krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
            let count = uses.entry(child).or_default();
            if *count == 0 {
                pending.push(child);
            }
            *count += 1;
        });
    }
    uses
}

/// The implicit coercions whose result is discarded, indexed by operand. A vector is required:
/// distinct coercion nodes can share one operand and all of them must be rewritten.
fn discarded_coercions(ir: &IrFile, uses: &HashMap<ExprId, usize>) -> HashMap<ExprId, Vec<ExprId>> {
    let mut discarded_uses = HashMap::<ExprId, usize>::default();

    // A block's statements are discarded expressions. If one of those expressions is itself a
    // block, its value is discarded too. Resolve that relation to a fixed point so a shared
    // coercion is considered discarded only when every reference to that coercion is discarded.
    for &parent in uses.keys() {
        if let IrExpr::Block { stmts, .. } = ir.expr(parent) {
            for &statement in stmts {
                *discarded_uses.entry(statement).or_default() += 1;
            }
        }
    }
    propagate_consumed_coercions(
        ir,
        uses,
        discarded_uses,
        Through::BlocksAndCoercions,
        |_| true,
    )
}

/// Implicit coercions over `unbox_nulls` whose result only feeds a null comparison (`== null`,
/// `!= null`, `=== null`, `!== null`). Non-empty blocks are excluded because kotlinc materializes
/// the unbox inside scopes such as `run { b.x } == null`.
fn null_compared_coercions(
    ir: &IrFile,
    uses: &HashMap<ExprId, usize>,
    unbox_nulls: &HashSet<ExprId>,
) -> HashMap<ExprId, Vec<ExprId>> {
    let is_null = |id: ExprId| matches!(ir.expr(id), IrExpr::Const(IrConst::Null));
    let mut null_compared_uses = HashMap::<ExprId, usize>::default();

    for &parent in uses.keys() {
        if let IrExpr::Equality {
            op: IrBinOp::Eq | IrBinOp::Ne | IrBinOp::RefEq | IrBinOp::RefNe,
            lhs,
            rhs,
            ..
        }
        | IrExpr::PrimitiveBinOp {
            op: IrBinOp::Eq | IrBinOp::Ne | IrBinOp::RefEq | IrBinOp::RefNe,
            lhs,
            rhs,
            ..
        } = *ir.expr(parent)
        {
            match (is_null(lhs), is_null(rhs)) {
                (true, false) => *null_compared_uses.entry(rhs).or_default() += 1,
                (false, true) => *null_compared_uses.entry(lhs).or_default() += 1,
                _ => {}
            }
        }
    }
    propagate_consumed_coercions(
        ir,
        uses,
        null_compared_uses,
        Through::EmptyBlocksAndCoercions,
        |arg| unbox_nulls.contains(&arg),
    )
}

/// What passes a consumer's use on to the value it wraps.
#[derive(Clone, Copy)]
enum Through {
    /// A block with no statements (`run { b.x } == null` materializes the unbox in a scope) and
    /// every implicit coercion: a generic read crosses the declaration's coercion and then the
    /// consumer's, and `null` is compared with the erased reference beneath both.
    EmptyBlocksAndCoercions,
    /// Every block tail, and every implicit coercion: a value nothing reads is popped as the
    /// callee left it, whatever coercions the checker stacked over it.
    BlocksAndCoercions,
}

/// Resolve direct consumer counts backward through `Block` tails (and, as `through` says,
/// implicit coercions) to a fixed point and group matched `ImplicitCoercion` nodes by their operand.
fn propagate_consumed_coercions(
    ir: &IrFile,
    uses: &HashMap<ExprId, usize>,
    mut consumed_uses: HashMap<ExprId, usize>,
    through: Through,
    mut include_operand: impl FnMut(ExprId) -> bool,
) -> HashMap<ExprId, Vec<ExprId>> {
    let mut fully_consumed = HashSet::default();
    loop {
        let newly_consumed: Vec<_> = uses
            .iter()
            .filter_map(|(&id, &total)| {
                (!fully_consumed.contains(&id) && consumed_uses.get(&id) == Some(&total))
                    .then_some(id)
            })
            .collect();
        if newly_consumed.is_empty() {
            break;
        }
        for id in newly_consumed {
            fully_consumed.insert(id);
            match ir.expr(id) {
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if matches!(through, Through::BlocksAndCoercions) || stmts.is_empty() => {
                    *consumed_uses.entry(*value).or_default() += 1;
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => {
                    *consumed_uses.entry(*arg).or_default() += 1;
                }
                _ => {}
            }
        }
    }

    let mut coercions = HashMap::<ExprId, Vec<ExprId>>::default();
    for (index, expression) in ir.exprs.iter().enumerate() {
        let id = index as ExprId;
        if !fully_consumed.contains(&id) {
            continue;
        }
        if let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = expression
        {
            if include_operand(*arg) {
                coercions.entry(*arg).or_default().push(id);
            } else if matches!(through, Through::EmptyBlocksAndCoercions) {
                // A coercion stacked over another one that reads the operand directly.
                let mut base = *arg;
                while let IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg: inner,
                    ..
                } = ir.expr(base)
                {
                    base = *inner;
                    if include_operand(base) {
                        coercions.entry(base).or_default().push(id);
                        break;
                    }
                }
            }
        }
    }
    coercions
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::{type_name, Ty};

    fn add_function_body(ir: &mut IrFile, body: ExprId, ret: Ty) {
        ir.functions.push(krusty::ir::IrFunction {
            name: format!("f{}", ir.functions.len()),
            params: vec![Ty::nullable(Ty::obj("kotlin/Any"))],
            ret,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
    }

    fn coercion(ir: &mut IrFile) -> (ExprId, ExprId) {
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::nullable(Ty::obj("kotlin/Any")),
        ));
        (argument, coercion)
    }

    #[test]
    fn nullable_unbox_is_not_cancelled_by_a_non_null_box() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        add_function_body(&mut ir, coercion, Ty::nullable(Ty::obj("kotlin/Any")));
        let value_class = type_name("fixture/Value");
        let mut operations = vec![
            (argument, BoxOp::UnboxNull(value_class)),
            (coercion, BoxOp::Box(value_class)),
        ];

        drop_rebox_round_trips(&mut operations, &mut ir);

        assert_eq!(operations.len(), 2);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn nullable_unbox_and_nullable_box_cancel_as_one_identity() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        add_function_body(&mut ir, coercion, Ty::nullable(Ty::obj("kotlin/Any")));
        let value_class = type_name("fixture/Value");
        let mut operations = vec![
            (argument, BoxOp::UnboxNull(value_class)),
            (coercion, BoxOp::BoxNull(value_class)),
        ];

        drop_rebox_round_trips(&mut operations, &mut ir);

        assert!(operations.is_empty());
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::Block {
                stmts,
                value: Some(value)
            } if stmts.is_empty() && *value == argument
        ));
    }

    #[test]
    fn shared_unbox_is_kept_when_another_use_does_not_rebox() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let round_trip = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let retained = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/OtherValue"),
        ));
        add_function_body(&mut ir, round_trip, Ty::obj("fixture/Value"));
        add_function_body(&mut ir, retained, Ty::obj("fixture/OtherValue"));
        let value_class = type_name("fixture/Value");
        let box_op = BoxOp::Box(value_class);
        let unbox_op = BoxOp::Unbox(value_class);
        let mut operations = vec![(argument, unbox_op), (round_trip, box_op)];

        drop_rebox_round_trips(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox_op), (round_trip, box_op)]);
        for coercion in [round_trip, retained] {
            assert!(matches!(
                ir.expr(coercion),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if *arg == argument
            ));
        }
    }

    #[test]
    fn every_discarded_coercion_sharing_an_operand_loses_its_unbox() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let first = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let second = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let nested_block = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(first),
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![nested_block, second],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(argument, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert!(operations.is_empty());
        for coercion in [first, second] {
            assert!(matches!(
                ir.expr(coercion),
                IrExpr::Block {
                    stmts,
                    value: Some(value)
                } if stmts.is_empty() && *value == argument
            ));
        }
    }

    #[test]
    fn a_discarded_read_of_a_carrier_handover_keeps_its_coercion() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::GetValue(0));
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            call,
            Ty::obj("kotlin/String"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![coercion],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        ir.value_class_suspend_calls.insert(
            call,
            krusty::ir::IrValueClassSuspendResult::Carrier {
                classifier: type_name("fixture/Value"),
                carrier: Ty::obj("kotlin/String"),
            },
        );
        let mut operations = Vec::new();

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == call
        ));
    }

    #[test]
    fn an_orphaned_read_does_not_keep_an_unbox_before_reboxing() {
        let mut ir = IrFile::default();
        let (argument, round_trip) = coercion(&mut ir);
        ir.add_expr(ir.expr(round_trip).clone());
        add_function_body(&mut ir, round_trip, Ty::nullable(Ty::obj("kotlin/Any")));
        let value_class = type_name("fixture/Value");
        let mut operations = vec![
            (argument, BoxOp::UnboxNull(value_class)),
            (round_trip, BoxOp::BoxNull(value_class)),
        ];

        drop_rebox_round_trips(&mut operations, &mut ir);

        assert!(operations.is_empty());
    }

    #[test]
    fn an_orphaned_coercion_does_not_keep_a_discarded_operands_unbox() {
        let mut ir = IrFile::default();
        let producer = ir.add_expr(IrExpr::GetValue(0));
        let assertion = IrExpr::NotNullAssert {
            operand: producer,
            check: krusty::ir::NullCheck::Source,
        };
        let argument = ir.add_expr(assertion);
        let discarded = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        // A replaced coercion can still point at the same assertion from outside every body.
        ir.add_expr(ir.expr(discarded).clone());
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![discarded],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        let mut operations = vec![(argument, BoxOp::UnboxNull(type_name("fixture/Value")))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert!(operations.is_empty());
        assert!(matches!(
            ir.expr(argument),
            IrExpr::NotNullAssert {
                operand,
                check: krusty::ir::NullCheck::Source,
            } if *operand == producer
        ));
        assert!(matches!(
            ir.expr(discarded),
            IrExpr::Block {
                stmts,
                value: Some(value)
            } if stmts.is_empty() && *value == argument
        ));
    }

    #[test]
    fn an_orphaned_statement_does_not_discard_a_returned_coercion() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        ir.add_expr(IrExpr::Block {
            stmts: vec![coercion],
            value: None,
        });
        add_function_body(&mut ir, coercion, Ty::nullable(Ty::obj("kotlin/Any")));
        let unbox = BoxOp::UnboxNull(type_name("fixture/Value"));
        let mut operations = vec![(argument, unbox)];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox)]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn retained_coercion_use_keeps_a_shared_operands_unbox() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let discarded = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let retained = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![discarded],
            value: Some(retained),
        });
        add_function_body(&mut ir, body, Ty::obj("fixture/Value"));
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(argument, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, BoxOp::Unbox(value_class))]);
        for coercion in [discarded, retained] {
            assert!(matches!(
                ir.expr(coercion),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if *arg == argument
            ));
        }
    }

    #[test]
    fn coercion_shared_by_discarded_and_retained_blocks_is_not_discarded() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![coercion],
            value: None,
        });
        let retained_body = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(coercion),
        });
        add_function_body(&mut ir, body, Ty::Unit);
        add_function_body(&mut ir, retained_body, Ty::obj("fixture/Value"));
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(argument, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, BoxOp::Unbox(value_class))]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn class_initializer_root_keeps_a_block_shared_with_discarded_code() {
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::GetValue(0));
        let nested = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(value),
        });
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            nested,
            Ty::obj("fixture/Value"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![nested, coercion],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        let mut class = krusty::ir::test_support::blank_class("fixture/Owner");
        class.has_primary_ctor = true;
        class.init_body = Some(nested);
        ir.add_class(class);
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(nested, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(nested, BoxOp::Unbox(value_class))]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == nested
        ));
    }

    #[test]
    fn no_primary_class_initializer_keeps_a_node_shared_with_discarded_code() {
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::GetValue(0));
        let nested = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(value),
        });
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            nested,
            Ty::obj("fixture/Value"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![nested, coercion],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        let mut class = krusty::ir::test_support::blank_class("fixture/Owner");
        class.init_body = Some(nested);
        ir.add_class(class);
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(nested, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(nested, BoxOp::Unbox(value_class))]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == nested
        ));
    }

    #[test]
    fn no_primary_class_roots_include_super_argument_frames() {
        let mut ir = IrFile::default();
        let root = ir.add_expr(IrExpr::GetValue(0));
        let mut class = krusty::ir::test_support::blank_class("fixture/Owner");
        class.super_arg_prelude = vec![root];
        class.super_args = vec![root];
        ir.add_class(class);

        assert_eq!(expression_use_counts(&ir).get(&root), Some(&2));
    }

    #[test]
    fn enum_entry_arguments_keep_a_node_shared_with_discarded_code() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let coercion = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::obj("fixture/Value"),
        ));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![coercion],
            value: None,
        });
        add_function_body(&mut ir, body, Ty::Unit);
        let mut class = krusty::ir::test_support::blank_class("fixture/Enum");
        class.is_enum = true;
        class.enum_entries.push(krusty::ir::IrEnumEntry {
            name: "VALUE".to_owned(),
            diagnostic_span: None,
            argument_prelude: vec![argument],
            args: vec![argument],
            constructor_parameter_types: vec![Ty::obj("fixture/Value")],
            constructor: krusty::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            default_parameters: Vec::new(),
            decl_line: 0,
            source_order: 0,
            subclass: None,
        });
        ir.add_class(class);
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(argument, BoxOp::Unbox(value_class))];

        drop_discarded_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, BoxOp::Unbox(value_class))]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn null_comparison_drops_nullable_unbox_across_equality_forms() {
        for (use_equality_node, op, null_on_left) in [
            (true, IrBinOp::Eq, false),
            (true, IrBinOp::Ne, true),
            (true, IrBinOp::RefEq, false),
            (true, IrBinOp::RefNe, true),
            (false, IrBinOp::Eq, false),
            (false, IrBinOp::Ne, true),
            (false, IrBinOp::RefEq, false),
            (false, IrBinOp::RefNe, true),
        ] {
            let mut ir = IrFile::default();
            let (argument, coercion) = coercion(&mut ir);
            let null = ir.add_expr(IrExpr::Const(IrConst::Null));
            let (lhs, rhs) = if null_on_left {
                (null, coercion)
            } else {
                (coercion, null)
            };
            let compare = ir.add_expr(if use_equality_node {
                IrExpr::Equality {
                    op,
                    mode: krusty::ir::EqualityMode::Structural,
                    lhs,
                    rhs,
                }
            } else {
                IrExpr::primitive_bin_op(op, lhs, rhs)
            });
            add_function_body(&mut ir, compare, Ty::Boolean);
            let value_class = type_name("fixture/Value");
            let mut operations = vec![(argument, BoxOp::UnboxNull(value_class))];

            drop_null_comparison_unboxes(&mut operations, &mut ir);

            assert!(
                operations.is_empty(),
                "expected empty ops for ({use_equality_node}, {op:?}, {null_on_left})"
            );
            assert!(matches!(
                ir.expr(coercion),
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() && *value == argument
            ));
        }
    }

    #[test]
    fn null_comparison_through_empty_block_drops_nullable_unbox() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        let empty_block = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(coercion),
        });
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, empty_block, null));
        add_function_body(&mut ir, compare, Ty::Boolean);
        let value_class = type_name("fixture/Value");
        let mut operations = vec![(argument, BoxOp::UnboxNull(value_class))];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert!(operations.is_empty());
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if stmts.is_empty() && *value == argument
        ));
    }

    #[test]
    fn null_comparison_through_non_empty_block_keeps_nullable_unbox() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        let stmt = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let non_empty_block = ir.add_expr(IrExpr::Block {
            stmts: vec![stmt],
            value: Some(coercion),
        });
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, non_empty_block, null));
        add_function_body(&mut ir, compare, Ty::Boolean);
        let unbox = BoxOp::UnboxNull(type_name("fixture/Value"));
        let mut operations = vec![(argument, unbox)];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox)]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn null_comparison_keeps_non_null_unbox() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, coercion, null));
        add_function_body(&mut ir, compare, Ty::Boolean);
        let unbox = BoxOp::Unbox(type_name("fixture/Value"));
        let mut operations = vec![(argument, unbox)];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox)]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn null_comparison_keeps_nullable_unbox_when_operand_has_retained_coercion() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::GetValue(0));
        let null_checked = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::nullable(Ty::obj("kotlin/String")),
        ));
        let retained = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            argument,
            Ty::nullable(Ty::obj("kotlin/String")),
        ));
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, null_checked, null));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![compare],
            value: Some(retained),
        });
        add_function_body(&mut ir, body, Ty::nullable(Ty::obj("kotlin/String")));
        let unbox = BoxOp::UnboxNull(type_name("fixture/Value"));
        let mut operations = vec![(argument, unbox)];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox)]);
        for coercion in [null_checked, retained] {
            assert!(matches!(
                ir.expr(coercion),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if *arg == argument
            ));
        }
    }

    #[test]
    fn null_comparison_keeps_nullable_unbox_when_coercion_is_also_returned() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, coercion, null));
        add_function_body(&mut ir, compare, Ty::Boolean);
        add_function_body(&mut ir, coercion, Ty::nullable(Ty::obj("kotlin/Any")));
        let unbox = BoxOp::UnboxNull(type_name("fixture/Value"));
        let mut operations = vec![(argument, unbox)];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert_eq!(operations, vec![(argument, unbox)]);
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == argument
        ));
    }

    #[test]
    fn orphaned_non_null_comparison_use_does_not_keep_nullable_unbox() {
        let mut ir = IrFile::default();
        let (argument, coercion) = coercion(&mut ir);
        ir.add_expr(ir.expr(coercion).clone());
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let compare = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, coercion, null));
        add_function_body(&mut ir, compare, Ty::Boolean);
        let mut operations = vec![(argument, BoxOp::UnboxNull(type_name("fixture/Value")))];

        drop_null_comparison_unboxes(&mut operations, &mut ir);

        assert!(operations.is_empty());
        assert!(matches!(
            ir.expr(coercion),
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if stmts.is_empty() && *value == argument
        ));
    }
}
