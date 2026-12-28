//! The JVM merge type of every value `when` once value classes are realized as their carriers.

use super::{erase, Under};
use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::jvm::physical_type::ir_ty_to_jvm;

/// The emitter merges a value `when`'s branches on the verifier-visible type recorded for it, not
/// on Kotlin's checked type. Once a value class has been realized as its carrier the merge frame
/// must use that same carrier (`SampleId?` over a non-null `String` field is `String`, including
/// its null branch); a semantic classifier there above erased branch values produces a
/// StackMapTable that claims `LSampleId;` above an actual `String`.
///
/// An exhaustive `when` result is itself that merge type, so it is erased in place. Every other
/// value `when` or `if` records that same realized JVM merge type in `ir.whens.exhaustive` (and its
/// erased JVM physical type when erasure changes it), so [`super::call_results::CallTypes`] reads
/// every value join from one table.
pub(super) fn erase_when_merges(ir: &mut IrFile, under: &Under) {
    for result in ir.whens.exhaustive.values_mut() {
        *result = erase(result, under);
    }
    let merges = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expression)| {
            let id = ExprId::try_from(id).expect("too many expressions");
            let IrExpr::When { branches, .. } = expression else {
                return None;
            };
            if !branches.iter().any(|(condition, _)| condition.is_none())
                || ir.whens.exhaustive.contains_key(&id)
            {
                return None;
            }
            if let Some(physical) = ir.physical_type(id) {
                return Some((id, physical, None));
            }
            let logical = ir.logical_type(id)?;
            let erased = erase(&logical, under);
            let physical = (erased != logical).then(|| ir_ty_to_jvm(&erased));
            Some((id, erased, physical))
        })
        .collect::<Vec<_>>();
    for (when, merge, physical) in merges {
        ir.whens.exhaustive.insert(when, merge);
        if let Some(physical) = physical {
            ir.set_physical_type(when, physical);
        }
    }
}
