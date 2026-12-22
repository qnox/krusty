//! `kotlinx.cinterop.typeOf<T>()` on a target whose runtime reads it as the companion of `T`.
//!
//! The call stays an ordinary dependency call through checking, lowering and inline
//! specialization, which binds its type argument like any other call's. kotlinc's interop
//! lowering replaces it with the companion object of `T`, the `CVariable.Type` that
//! `sizeOf<T>()`, `alignOf<T>()` and `alloc<T>()` read. A target that asks for this
//! ([`krusty::backend::CommonIrPreparation::interop_type_of`]) replaces each emitted call of that exact
//! declaration in place, so the dependency inventory roots the companion like any other object a
//! body reads. A use whose type argument is still a reified parameter of an inline template stays
//! for its call site's specialization.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::fx_hash::HashSet;
use krusty::ir::{Callee, IrExpr, IrFile};

/// Replace each call of `typeOf` whose type argument is a class with a companion object by that
/// companion. A class without one is a diagnostic: the stdlib body only throws.
pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    let mut seen = HashSet::default();
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    for root in roots {
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call { callee, .. } = ir.expr(expression) else {
                continue;
            };
            let Callee::External {
                target,
                substitutions,
                ret,
                ..
            } = &**callee
            else {
                continue;
            };
            let [substitution] = substitutions.as_slice() else {
                continue;
            };
            if !facts.type_of_targets.contains(target) {
                continue;
            }
            let (ret, argument) = (*ret, substitution.value);
            let class = argument.non_null();
            if class.is_ty_param() {
                continue;
            }
            let Some(companion) = class
                .obj_internal()
                .and_then(|name| facts.classifiers.classifier(name))
                .and_then(|fact| {
                    fact.companion
                        .as_ref()
                        .map(|(_field, companion)| *companion)
                })
            else {
                return Err(format!(
                    "`typeOf<{}>()` has no companion object to read as its `CVariable.Type`",
                    class
                        .obj_internal()
                        .map_or_else(String::new, |name| name.render())
                ));
            };
            ir.exprs[expression as usize] = IrExpr::SingletonValue {
                classifier: companion,
            };
            ir.set_logical_type(expression, ret);
        }
    }
    Ok(())
}
