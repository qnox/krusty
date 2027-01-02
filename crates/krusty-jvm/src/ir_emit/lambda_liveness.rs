//! Which lambda implementations a file's emission writes a method for.
//!
//! Whether an implementation is used is known for certain only once the code is emitted: a lambda
//! that becomes a function object records itself. The checked IR predicts it for almost every file,
//! so a pass first emits without the predicted-dead implementations and keeps those bytes when the
//! pass confirms the prediction. Otherwise the file is discovered as if nothing were predicted and
//! emitted again.

use super::{function_reference_target, splice_called_impls, EmitRun};
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, FunId, IrExpr, IrFile};

type ClassFiles = Vec<(String, Vec<u8>)>;

/// Run `emit_pass` until its classes hold exactly the live lambda implementations, and return them.
pub(super) fn emit_live(
    ir: &IrFile,
    run: &EmitRun,
    mut emit_pass: impl FnMut() -> Option<ClassFiles>,
) -> Option<ClassFiles> {
    run.dead_lambdas.borrow_mut().clear();
    run.rescued_lambdas.borrow_mut().clear();
    let mut candidates = dead_candidates(ir);
    candidates.retain(|function| !run.retained_lambdas.contains(function));
    let predicted = predicted_dead(ir, &candidates);
    if !predicted.is_empty() {
        run.dead_lambdas.borrow_mut().clone_from(&predicted);
        let pass = Pass::run(ir, run, &candidates, &mut emit_pass)?;
        // A predicted implementation holds no lambda of its own, so eliding its method hid no use:
        // a confirmed prediction is exactly what a discovery pass would have found.
        if pass.rescued.is_empty() && pass.dead == predicted {
            if !pass.machines_to_build {
                return Some(pass.classes);
            }
            drop(pass);
            return emit_pass();
        }
        run.dead_lambdas.borrow_mut().clear();
    }
    // Discovery. A MUST-INLINE lambda whose call-site splice FELL BACK to a real `invokedynamic`
    // must be rescued; rescuing its previously elided body can expose another fallback call-site
    // referencing an inner must-inline lambda, so iterate until the rescued set is stable.
    let discovered = loop {
        let rescued = run.rescued_lambdas.borrow().clone();
        let pass = Pass::run(ir, run, &candidates, &mut emit_pass)?;
        if pass.rescued == rescued {
            break pass;
        }
        run.rescued_lambdas.borrow_mut().clone_from(&pass.rescued);
    };
    // A coroutine machine the emission owns is built on the next pass, from what this one learned
    // about the post-splice frame: those functions need the re-emit whether or not any lambda
    // turned out dead.
    if discovered.dead.is_empty() && !discovered.machines_to_build {
        return Some(discovered.classes);
    }
    run.dead_lambdas.borrow_mut().clone_from(&discovered.dead);
    drop(discovered);
    emit_pass()
}

/// One emission of the file and what it showed about its lambda implementations.
struct Pass {
    classes: ClassFiles,
    /// The candidates no emitted closure references.
    dead: HashSet<FunId>,
    /// The must-inline implementations an emitted closure references after all.
    rescued: HashSet<FunId>,
    machines_to_build: bool,
}

impl Pass {
    fn run(
        ir: &IrFile,
        run: &EmitRun,
        candidates: &HashSet<FunId>,
        emit_pass: &mut impl FnMut() -> Option<ClassFiles>,
    ) -> Option<Self> {
        run.used_lambdas.borrow_mut().clear();
        run.machine_plans.borrow_mut().clear();
        let classes = emit_pass()?;
        let used = run.used_lambdas.borrow();
        Some(Self {
            classes,
            dead: candidates
                .iter()
                .copied()
                .filter(|fid| !used.contains(fid))
                .collect(),
            // A bare-return impl is never rescued — it is not a valid standalone method — and is
            // not in `must_inline_lambdas`.
            rescued: used
                .iter()
                .copied()
                .filter(|fid| ir.must_inline_lambdas.contains(fid))
                .collect(),
            machines_to_build: !run.machine_plans.borrow().is_empty(),
        })
    }
}

/// The lambda implementations whose method is dropped when no emitted closure references them.
/// Discovery emits facade and class code, so this applies equally to helpers owned by a class: a
/// lambda spliced into a constructor or accessor must not leave a dead `$lambda` method behind. An
/// indy inside a dead lambda still marks its inner lambda used, so a nested-dead chain keeps the
/// inner method — rare, and conservative.
///
/// An anonymous function's impl is reached by an `invokestatic` the SPLICE emits, never by an
/// `invokedynamic` — discovery would otherwise read it as dead and drop the method the splice calls.
fn dead_candidates(ir: &IrFile) -> HashSet<FunId> {
    let spliced_as_a_call = splice_called_impls(ir);
    let function_reference_targets: HashSet<FunId> = ir
        .classes
        .iter()
        .filter_map(|class| class.func_ref.as_ref())
        .filter_map(|reference| function_reference_target(ir, reference))
        .collect();
    ir.lambda_own_params_from
        .keys()
        .filter(|&&fid| {
            !spliced_as_a_call.contains(&fid)
                && !function_reference_targets.contains(&fid)
                && !ir.inline_only_fns.contains(&fid)
                && ir
                    .functions
                    .get(fid as usize)
                    .is_some_and(|f| f.dispatch_receiver.is_none())
        })
        .copied()
        .collect()
}

/// The candidates the IR already shows as dead: passed to an inline parameter, or referenced by no
/// lambda value at all. An implementation whose body holds a lambda is left to discovery, since
/// eliding it would hide that inner use.
fn predicted_dead(ir: &IrFile, candidates: &HashSet<FunId>) -> HashSet<FunId> {
    let inlined = crate::inline_parameters::inlined_lambda_implementations(ir);
    let referenced: HashSet<FunId> = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Lambda { impl_fn, .. } => Some(*impl_fn),
            _ => None,
        })
        .collect();
    candidates
        .iter()
        .copied()
        .filter(|fid| inlined.contains(fid) || !referenced.contains(fid))
        .filter(|&fid| {
            ir.functions[fid as usize]
                .body
                .is_none_or(|body| !holds_lambda(ir, body))
        })
        .collect()
}

fn holds_lambda(ir: &IrFile, root: ExprId) -> bool {
    let mut pending = vec![root];
    while let Some(expression) = pending.pop() {
        if matches!(ir.expr(expression), IrExpr::Lambda { .. }) {
            return true;
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrFunction;
    use krusty::types::Ty;

    /// A lambda implementation no lambda value references.
    fn unreferenced_lambda(ir: &mut IrFile) -> FunId {
        let body = ir.add_expr(IrExpr::UnitInstance);
        let implementation = ir.add_fun(IrFunction {
            name: "box$lambda$0".to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.lambda_own_params_from.insert(implementation, 0);
        implementation
    }

    /// The dead set each pass ran with, when every pass emits a closure for `used`.
    fn passes(ir: &IrFile, used: &[FunId]) -> Vec<Vec<FunId>> {
        let run = EmitRun::default();
        let mut seen = Vec::new();
        emit_live(ir, &run, || {
            seen.push(run.dead_lambdas.borrow().iter().copied().collect());
            run.used_lambdas.borrow_mut().extend(used.iter().copied());
            Some(Vec::new())
        })
        .expect("every pass emits");
        seen
    }

    #[test]
    fn a_confirmed_prediction_emits_once() {
        let mut ir = IrFile::default();
        let implementation = unreferenced_lambda(&mut ir);

        assert_eq!(passes(&ir, &[]), vec![vec![implementation]]);
    }

    #[test]
    fn a_refuted_prediction_is_discovered_from_scratch() {
        let mut ir = IrFile::default();
        let implementation = unreferenced_lambda(&mut ir);

        assert_eq!(
            passes(&ir, &[implementation]),
            vec![vec![implementation], vec![]]
        );
    }
}
