//! Discovery fixed-point loop for rescuing fallen-back must-inline lambdas.

use super::EmitRun;
use krusty::fx_hash::HashSet;
use krusty::ir::IrFile;

/// Results of running discovery emission passes until the set of rescued must-inline lambdas
/// reaches a fixed point.
pub(super) struct DiscoveredLambdas {
    pub(super) first: Vec<(String, Vec<u8>)>,
    pub(super) used: HashSet<u32>,
    pub(super) rescued: HashSet<u32>,
    pub(super) machines_to_build: bool,
}

/// Emit everything not elided (plus any already-rescued must-inline impls), recording live
/// closure implementations. A lambda spliced by the inliner emits neither realization. A
/// MUST-INLINE message lambda whose call-site splice FELL BACK to a real `invokedynamic` (recorded
/// in `used_lambdas`) must be rescued (`rescued_lambdas`); rescuing its previously elided body can
/// expose another fallback call-site referencing an inner must-inline lambda, so iterate until the
/// rescued set reaches a fixed point.
pub(super) fn discover_rescued_lambdas(
    ir: &IrFile,
    run: &EmitRun,
    mut emit_discovery: impl FnMut() -> Option<Vec<(String, Vec<u8>)>>,
) -> Option<DiscoveredLambdas> {
    run.dead_lambdas.borrow_mut().clear();
    let mut rescued = HashSet::default();
    loop {
        run.used_lambdas.borrow_mut().clear();
        run.machine_plans.borrow_mut().clear();
        run.rescued_lambdas.borrow_mut().clone_from(&rescued);
        let pass_bytes = emit_discovery()?;
        let used = run.used_lambdas.borrow().clone();
        // A bare-return impl is never rescued — it is not a valid standalone method — and is not
        // in `must_inline_lambdas`.
        let next_rescued: HashSet<u32> = used
            .iter()
            .copied()
            .filter(|fid| ir.must_inline_lambdas.contains(fid))
            .collect();
        if next_rescued == rescued {
            let machines_to_build = !run.machine_plans.borrow().is_empty();
            return Some(DiscoveredLambdas {
                first: pass_bytes,
                used,
                rescued,
                machines_to_build,
            });
        }
        rescued = next_rescued;
    }
}
