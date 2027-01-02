//! Constant conditions decide which `when` branches the JVM backend writes at all.
//!
//! kotlinc's `visitWhen` never visits a branch behind a `false` condition, nor anything after a
//! `true` one, so it writes no class that such a branch declares. Names were assigned with those
//! declarations counted, so pruning happens after naming and before any class is realized.

use krusty::fx_hash::HashSet;
use krusty::ir::{
    for_each_child, ClassId, ClassOwnership, ExprId, FunId, IrCheckedOperation, IrConst, IrExpr,
    IrFile,
};

use super::lambda_classes::emitted_roots;
use crate::ir_emit::{LambdaMode, LambdaModes};

/// Mark the classes declared only in branches a constant condition rules out
/// [`ClassOwnership::Unwritten`], and return the lambda implementations written all the same.
///
/// The branches themselves stay: emission never visits their code, and kotlinc's lowerings have run
/// over it, so what they claim there is still written.
pub(crate) fn realize(ir: &mut IrFile, modes: LambdaModes) -> HashSet<FunId> {
    let roots = dead_roots(ir);
    if roots.is_empty() {
        return HashSet::default();
    }
    let dead = subtree(ir, roots.clone());
    let mut declared = HashSet::default();
    let mut pending: Vec<ClassId> = dead.iter().filter_map(|&node| declares(ir, node)).collect();
    // A class a dead class declares in its own members is just as dead.
    while let Some(class) = pending.pop() {
        if declared.insert(class) {
            let code = class_code(ir, class);
            pending.extend(code.iter().filter_map(|&node| declares(ir, node)));
        }
    }
    let dead_members: HashSet<ExprId> = declared
        .iter()
        .flat_map(|&class| class_code(ir, class))
        .collect();
    let live_roots = emitted_roots(ir, true)
        .into_iter()
        .filter(|root| !dead_members.contains(root))
        .collect();
    let live = subtree_outside(ir, live_roots, &roots.into_iter().collect());
    for &node in &live {
        if let Some(class) = declares(ir, node) {
            declared.remove(&class);
        }
    }
    let retained = lifted_lambdas(ir, modes, dead.difference(&live).copied());
    // Later passes realize a class for a closure or a reference wherever one is in the arena.
    for &node in dead.difference(&live) {
        let realizes_a_class = matches!(
            ir.expr(node),
            IrExpr::Lambda { .. } | IrExpr::CallableReference(_)
        ) || matches!(
            ir.expr(node),
            IrExpr::Checked(checked)
                if matches!(checked.as_ref(), IrCheckedOperation::PropertyReference { .. })
        );
        if realizes_a_class {
            ir.exprs[node as usize] = empty_block();
        }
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

/// The conditions and bodies of `when` branches that constant conditions rule out.
fn dead_roots(ir: &IrFile) -> Vec<ExprId> {
    let mut dead = Vec::new();
    let initializers = instance_initializers(ir);
    for when in 0..ir.exprs.len() as ExprId {
        let IrExpr::When { branches, .. } = ir.expr(when) else {
            continue;
        };
        // `&&` and `||` are intrinsics to kotlinc, not branches of a `when`.
        if ir.short_circuits.contains_key(&when) || initializers.contains(&when) {
            continue;
        }
        let mut taken = false;
        for &(condition, body) in branches {
            let value = condition.and_then(|condition| constant(ir, condition));
            if taken {
                dead.extend(condition);
                dead.push(body);
            } else if value == Some(false) {
                dead.push(body);
            } else {
                taken = value == Some(true);
            }
        }
    }
    dead
}

/// The code instances initialize themselves with. kotlinc moves the classes declared there into
/// the class before it looks at any condition, so it writes them all, unlike those of an object's
/// or a companion's initializer.
fn instance_initializers(ir: &IrFile) -> HashSet<ExprId> {
    let roots = ir
        .classes
        .iter()
        .filter(|class| !class.is_object || class.is_anonymous_object)
        .flat_map(|class| {
            class.init_body.into_iter().chain(
                class
                    .properties
                    .iter()
                    .filter_map(|property| property.initializer),
            )
        })
        .collect();
    subtree(ir, roots)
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
    subtree_outside(ir, roots, &HashSet::default())
}

/// The code under `roots`, the trees under `excluded` left out.
fn subtree_outside(ir: &IrFile, roots: Vec<ExprId>, excluded: &HashSet<ExprId>) -> HashSet<ExprId> {
    let mut pending = roots;
    let mut seen = HashSet::default();
    while let Some(node) = pending.pop() {
        if !excluded.contains(&node) && seen.insert(node) {
            for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
        }
    }
    seen
}

/// The local or anonymous class `node` is the declaration of.
fn declares(ir: &IrFile, node: ExprId) -> Option<ClassId> {
    match ir.expr(node) {
        IrExpr::LocalClassDeclaration(class) => Some(*class),
        IrExpr::New { internal, .. } => ir
            .classes
            .iter()
            .position(|class| class.fq_name == *internal && class.is_anonymous_object)
            .map(|class| class as ClassId),
        _ => None,
    }
}

/// Every piece of code `class` owns.
fn class_roots(ir: &IrFile, class: ClassId) -> Vec<ExprId> {
    let class = &ir.classes[class as usize];
    let mut roots: Vec<ExprId> = class
        .methods
        .iter()
        .filter_map(|&function| ir.functions[function as usize].body)
        .collect();
    roots.extend(class.init_body);
    roots.extend(class.super_arg_prelude.iter().copied());
    roots.extend(class.super_args.iter().copied());
    roots.extend(
        class
            .properties
            .iter()
            .filter_map(|property| property.initializer),
    );
    for constructor in &class.secondary_ctors {
        roots.extend(constructor.body.iter().copied());
        roots.extend(constructor.defaults.iter().copied().flatten());
        roots.extend(constructor.delegate_prelude.iter().copied());
        roots.extend(constructor.delegate_args.iter().copied());
    }
    roots
}

/// The code of a class that is not written, its lambdas' bodies included: none of them is lifted
/// anywhere else.
fn class_code(ir: &IrFile, class: ClassId) -> HashSet<ExprId> {
    let mut code = HashSet::default();
    let mut pending = class_roots(ir, class);
    while let Some(node) = pending.pop() {
        if code.insert(node) {
            if let IrExpr::Lambda { impl_fn, .. } = ir.expr(node) {
                pending.extend(ir.functions[*impl_fn as usize].body);
            }
            for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
        }
    }
    code
}
