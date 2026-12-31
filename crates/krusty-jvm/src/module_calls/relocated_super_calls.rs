//! `super` calls written in a body the JVM compiles into a class of its own. A nonvirtual
//! invocation is legal only inside the class it names, so such a call reaches its member through
//! the class's accessor, as one on an enclosing instance does.

use krusty::fx_hash::HashSet;
use krusty::ir::{for_each_child, Callee, ExprId, FunId, IrExpr, IrFile};

/// The `super` calls in a lambda's own class and in the lambdas nested in it. A lambda class is
/// either realized already, its body being one of its methods, or a suspend literal that coroutine
/// lowering turns into one. A literal an inline call splices stays in its caller's class.
pub(super) fn find(ir: &IrFile) -> HashSet<ExprId> {
    let suspends = ir.suspend_funs.iter().copied().collect::<HashSet<FunId>>();
    let body = |function: FunId| ir.functions[function as usize].body;
    let mut pending = ir
        .classes
        .iter()
        .filter(|class| class.lambda.is_some())
        .flat_map(|class| class.methods.iter().copied())
        .filter_map(body)
        .collect::<Vec<_>>();
    for (node, expression) in ir.exprs.iter().enumerate() {
        let IrExpr::Lambda { impl_fn, .. } = expression else {
            continue;
        };
        let node = u32::try_from(node).expect("expression arena exceeds u32");
        if suspends.contains(impl_fn) && !crate::lambda_classes::inline_call_argument(ir, node) {
            pending.extend(body(*impl_fn));
        }
    }
    let mut seen = HashSet::default();
    let mut found = HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        match &ir.exprs[current as usize] {
            IrExpr::Call { callee, .. } if matches!(**callee, Callee::Super { .. }) => {
                found.insert(current);
            }
            IrExpr::Lambda { impl_fn, .. } => pending.extend(body(*impl_fn)),
            _ => {}
        }
        for_each_child(&ir.exprs, current, &mut |child| pending.push(child));
    }
    found
}
