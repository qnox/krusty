//! `kotlinx.cinterop.typeOf<T>()` on a target whose runtime reads it as the companion of `T`.
//!
//! The call stays an ordinary dependency call through checking, lowering and inline
//! specialization, which binds its type argument like any other call's. kotlinc's interop
//! lowering replaces it with the companion object of `T`, the `CVariable.Type` that
//! `sizeOf<T>()`, `alignOf<T>()` and `alloc<T>()` read. A target that asks for this
//! ([`krusty::backend::CommonIrPreparation::target_calls`]) replaces each emitted call of that exact
//! declaration in place, so the dependency inventory roots the companion like any other object a
//! body reads. A use whose type argument is still a reified parameter of an inline template stays
//! for its call site's specialization.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::fx_hash::HashSet;
use krusty::ir::{Callee, IrExpr, IrFile};
use krusty::types::TypeName;

/// One emitted call of `typeOf`: the expression, its result type and its type argument.
struct TypeOfCall {
    expression: krusty::ir::ExprId,
    ret: krusty::types::Ty,
    argument: krusty::types::Ty,
}

fn type_of_calls(ir: &IrFile, facts: &TargetCallFacts<'_>) -> Vec<TypeOfCall> {
    let mut seen = HashSet::default();
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    let mut calls = Vec::new();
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
            let argument = substitution.value;
            // A reified parameter of an inline template waits for its call site.
            if argument.non_null().is_ty_param() {
                continue;
            }
            calls.push(TypeOfCall {
                expression,
                ret: *ret,
                argument,
            });
        }
    }
    calls
}

/// The companion object of the class `argument` names. An interop struct's generated companion
/// is one object per struct for the whole program, as in Kotlin/Native, which the dependency unit
/// that owns it builds from its qualified `@CStruct.VarType`.
fn companion_of(
    facts: &TargetCallFacts<'_>,
    argument: krusty::types::Ty,
) -> Result<TypeName, String> {
    let class = argument.non_null();
    class
        .obj_internal()
        .and_then(|name| facts.classifiers.classifier(name))
        .and_then(|fact| {
            fact.companion
                .as_ref()
                .map(|(_field, companion)| *companion)
        })
        .ok_or_else(|| {
            format!(
                "`typeOf<{}>()` has no companion object to read as its `CVariable.Type`",
                class
                    .obj_internal()
                    .map_or_else(String::new, |name| name.render())
            )
        })
}

/// The companion objects of the classes a `typeOf` call is bound to; a class without one is
/// reported where the call is realized.
pub fn companions(
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    classes: &[TypeName],
) -> Vec<TypeName> {
    let mut companions = Vec::new();
    for class in classes {
        let companion = classifiers.classifier(*class).and_then(|fact| {
            fact.companion
                .as_ref()
                .map(|(_field, companion)| *companion)
        });
        if let Some(companion) = companion {
            if !companions.contains(&companion) {
                companions.push(companion);
            }
        }
    }
    companions
}

/// Replace each call of `typeOf` whose type argument is a class with a companion object by that
/// companion. A class without one is a diagnostic: the stdlib body only throws.
pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    for call in type_of_calls(ir, facts) {
        let companion = companion_of(facts, call.argument)?;
        ir.exprs[call.expression as usize] = IrExpr::SingletonValue {
            classifier: companion,
        };
        ir.set_logical_type(call.expression, call.ret);
    }
    Ok(())
}
