//! Constant conditions decide which `when` branches the JVM backend writes at all.
//!
//! kotlinc's `visitWhen` never visits a branch behind a `false` condition, nor anything after a
//! `true` one, so it writes no class that such a branch declares. Names were assigned with those
//! declarations counted, so pruning happens after naming and before any class is realized.

use krusty::fx_hash::HashSet;
use krusty::ir::{for_each_child, ClassId, ClassOwnership, ExprId, FunId, IrConst, IrExpr, IrFile};

use super::lambda_classes::emitted_roots;
use crate::ir_emit::{LambdaMode, LambdaModes};

/// Prune every branch a constant condition rules out, mark the classes declared only there
/// [`ClassOwnership::Unwritten`], and return the lambda implementations still written.
pub(crate) fn realize(ir: &mut IrFile, modes: LambdaModes) -> HashSet<FunId> {
    let dead_roots = prune(ir);
    if dead_roots.is_empty() {
        return HashSet::default();
    }
    let dead = subtree(ir, dead_roots);
    let mut declared = HashSet::default();
    let mut pending: Vec<ClassId> = dead.iter().filter_map(|&node| declares(ir, node)).collect();
    // A class a dead class declares in its own members is just as dead.
    while let Some(class) = pending.pop() {
        if declared.insert(class) {
            let members = subtree(ir, class_roots(ir, class));
            pending.extend(members.iter().filter_map(|&node| declares(ir, node)));
        }
    }
    let dead_members: HashSet<ExprId> = declared
        .iter()
        .flat_map(|&class| class_roots(ir, class))
        .collect();
    let live_roots = emitted_roots(ir, true)
        .into_iter()
        .filter(|root| !dead_members.contains(root))
        .collect();
    let live = subtree(ir, live_roots);
    for &node in &live {
        if let Some(class) = declares(ir, node) {
            declared.remove(&class);
        }
    }
    let retained = lifted_lambdas(ir, modes, dead.difference(&live).copied());
    // Later passes may scan the whole arena, so nothing dead keeps its operation.
    for &node in dead.difference(&live) {
        ir.exprs[node as usize] = empty_block();
        ir.drop_compiled_inline_call(node);
    }
    for class in declared {
        ir.classes[class as usize].ownership = ClassOwnership::Unwritten;
    }
    retained
}

/// kotlinc lifts a lambda it compiles to `invokedynamic` into a method before it looks at any
/// condition, so that method is written even when the lambda's only use is dead.
fn lifted_lambdas(
    ir: &IrFile,
    modes: LambdaModes,
    dead: impl Iterator<Item = ExprId>,
) -> HashSet<FunId> {
    let inlined = crate::inline_parameters::inlined_lambda_implementations(ir);
    dead.filter_map(|node| {
        let IrExpr::Lambda { impl_fn, sam, .. } = ir.expr(node) else {
            return None;
        };
        let mode = if sam.is_some() {
            modes.sam_conversions
        } else {
            modes.lambdas
        };
        (mode == LambdaMode::Indy
            && !inlined.contains(impl_fn)
            && !ir.suspend_funs.contains(impl_fn))
        .then_some(*impl_fn)
    })
    .collect()
}

fn empty_block() -> IrExpr {
    IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    }
}

/// Cut the dead arms out of every `when`, returning the roots of what was cut.
fn prune(ir: &mut IrFile) -> Vec<ExprId> {
    let mut dead = Vec::new();
    for when in 0..ir.exprs.len() as ExprId {
        let IrExpr::When { branches, .. } = ir.expr(when) else {
            continue;
        };
        // `&&` and `||` are intrinsics to kotlinc, not branches of a `when`.
        if ir.short_circuits.contains_key(&when) {
            continue;
        }
        let mut branches = branches.clone();
        let mut taken = false;
        let mut changed = false;
        for (condition, body) in &mut branches {
            let value = condition.and_then(|condition| constant(ir, condition));
            if !taken && value != Some(false) {
                taken = value == Some(true);
                continue;
            }
            if taken {
                if let Some(condition) = condition {
                    dead.push(*condition);
                    *condition = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
                }
            }
            dead.push(*body);
            *body = ir.add_expr(empty_block());
            changed = true;
        }
        if changed {
            let IrExpr::When {
                branches: stored, ..
            } = &mut ir.exprs[when as usize]
            else {
                unreachable!("`when` was just read");
            };
            *stored = branches;
        }
    }
    dead
}

/// The value kotlinc knows a condition to have: a literal, or a negation of one.
fn constant(ir: &IrFile, condition: ExprId) -> Option<bool> {
    match ir.expr(condition) {
        IrExpr::Const(IrConst::Boolean(value)) => Some(*value),
        _ if ir.negations.contains(&condition) => {
            let mut operands = Vec::new();
            for_each_child(&ir.exprs, condition, &mut |child| operands.push(child));
            constant(ir, *operands.first()?).map(|value| !value)
        }
        _ => None,
    }
}

fn subtree(ir: &IrFile, roots: Vec<ExprId>) -> HashSet<ExprId> {
    let mut pending = roots;
    let mut seen = HashSet::default();
    while let Some(node) = pending.pop() {
        if seen.insert(node) {
            for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
        }
    }
    seen
}

/// The local or anonymous class `node` is the declaration of.
fn declares(ir: &IrFile, node: ExprId) -> Option<ClassId> {
    if let Some(&class) = ir.local_class_declarations.get(&node) {
        return Some(class);
    }
    let IrExpr::New { internal, .. } = ir.expr(node) else {
        return None;
    };
    ir.classes
        .iter()
        .position(|class| class.fq_name == *internal && class.is_anonymous_object)
        .map(|class| class as ClassId)
}

fn class_roots(ir: &IrFile, class: ClassId) -> Vec<ExprId> {
    let class = &ir.classes[class as usize];
    let methods = class
        .methods
        .iter()
        .filter_map(|&function| ir.functions[function as usize].body);
    methods.chain(class.init_body).collect()
}
