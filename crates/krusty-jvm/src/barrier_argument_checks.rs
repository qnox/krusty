//! A type-safe collection member takes any object on the JVM and answers for a value of the wrong
//! type itself, so kotlinc writes no implicit not-null cast on the arguments it checks:
//! `list.contains(java())` passes a `null` on. This holds for the builtin declaration and for every
//! override of it.

use krusty::backend::CheckedBackendCallables;
use krusty::fir::{CallableId, ResolvedFunctionOverrideTarget};
use krusty::ir::{Callee, ExprId, IrExpr, IrFile, IrVirtualTarget};
use krusty::libraries::CollectionBarrier;

/// The source overrides of type-safe declarations, by the identity their calls name them with.
struct Overrides(Vec<(CallableId, CollectionBarrier)>);

impl Overrides {
    fn of(ir: &IrFile) -> Self {
        Self(
            ir.function_overrides
                .values()
                .flatten()
                .filter_map(|edge| match edge.implementation {
                    ResolvedFunctionOverrideTarget::Module(module) => {
                        Some((module, edge.collection_barrier?))
                    }
                    ResolvedFunctionOverrideTarget::External(_) => None,
                })
                .collect(),
        )
    }

    fn module(&self, target: CallableId) -> Option<CollectionBarrier> {
        self.0
            .iter()
            .find_map(|(module, barrier)| (*module == target).then_some(*barrier))
    }

    /// A direct call of a member declared in this file.
    fn member(&self, ir: &IrFile, class: u32, index: u32) -> Option<CollectionBarrier> {
        let function = *ir
            .classes
            .get(class as usize)?
            .methods
            .get(index as usize)?;
        self.0.iter().find_map(|(module, barrier)| {
            (ir.checked_callable_functions.get(module) == Some(&function)).then_some(*barrier)
        })
    }
}

/// kotlinc omits the casts where the declaration checks its one argument: `contains`, `indexOf`,
/// `get`, `remove(element)`. `MutableMap.remove(key, value)` checks two and keeps them.
fn checks_its_argument(barrier: &CollectionBarrier) -> bool {
    barrier.checked_parameters.len() == 1
}

/// Remove the implicit casts on the arguments a type-safe declaration checks itself.
pub(super) fn omit(ir: &mut IrFile, callables: &CheckedBackendCallables) {
    let overrides = Overrides::of(ir);
    let external = |target| {
        callables
            .callable(target)
            .and_then(|callable| callable.collection_barrier)
    };
    let declared = |target| match target {
        ResolvedFunctionOverrideTarget::Module(module) => overrides.module(module),
        ResolvedFunctionOverrideTarget::External(identity) => external(identity),
    };
    let mut unchecked: Vec<ExprId> = Vec::new();
    for expr in &ir.exprs {
        match expr {
            IrExpr::Call { callee, args, .. } => {
                let barrier = match callee.as_ref() {
                    Callee::External { target, .. } => external(*target),
                    Callee::Module { target, .. } => overrides.module(*target),
                    Callee::Virtual {
                        target: Some(IrVirtualTarget::Function(target)),
                        ..
                    } => declared(*target),
                    Callee::Virtual {
                        module_target: Some(target),
                        ..
                    } => overrides.module(*target),
                    _ => None,
                };
                if barrier.filter(checks_its_argument).is_some() {
                    unchecked.extend(args.first());
                }
            }
            IrExpr::MethodCall {
                class, index, args, ..
            } => {
                let barrier = overrides.member(ir, *class, *index);
                if barrier.filter(checks_its_argument).is_some() {
                    unchecked.extend(args.first().copied().flatten());
                }
            }
            _ => {}
        }
    }
    for argument in unchecked {
        omit_cast(ir, argument);
    }
}

/// Rewrite the implicit cast under `argument`'s coercions into its operand.
fn omit_cast(ir: &mut IrFile, argument: ExprId) {
    let mut current = argument;
    loop {
        match &ir.exprs[current as usize] {
            IrExpr::TypeOp { arg, .. } => current = *arg,
            IrExpr::NotNullAssert { operand, check } if check.is_implicit() => {
                let operand = *operand;
                ir.exprs[current as usize] = IrExpr::Block {
                    stmts: Vec::new(),
                    value: Some(operand),
                };
                return;
            }
            _ => return,
        }
    }
}
