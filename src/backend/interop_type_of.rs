//! `kotlinx.cinterop.typeOf<T>()` once inline specialization has named `T`.
//!
//! kotlinc's interop lowering replaces the call with the companion object of `T`, which is the
//! `CVariable.Type` that `sizeOf<T>()`, `alignOf<T>()` and `alloc<T>()` read. This pass does the
//! same for every emitted use, in place, so the companion is an ordinary singleton read that the
//! dependency inventory roots like any other object a body reads. A use whose type argument is
//! still a reified parameter of an inline template stays, for the call site's specialization.

use super::BackendClassifierSource;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, IrExpr, IrFile, IrIntrinsic};
use crate::types::TypeName;

/// Replace each `typeOf<T>()` whose `T` is a class with a companion object by that companion.
pub fn realize(ir: &mut IrFile, classifiers: &dyn BackendClassifierSource) -> Result<(), String> {
    let mut seen = HashSet::default();
    let mut roots = crate::ir::emitted_body_roots(ir);
    roots.extend(super::enums::emitted_use_roots(ir));
    for root in roots {
        for expression in crate::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call { callee, .. } = ir.expr(expression) else {
                continue;
            };
            let Callee::Intrinsic {
                operation: IrIntrinsic::InteropTypeOf { classifier },
                ret,
            } = &**callee
            else {
                continue;
            };
            let (ret, classifier) = (*ret, *classifier);
            let class = classifier.non_null();
            if class.is_ty_param() {
                continue;
            }
            let Some(companion) = companion_of(classifiers, class) else {
                return Err(format!(
                    "`typeOf<{class:?}>()` has no companion object to read as its `CVariable.Type`"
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

/// The companion object of the class `classifier` names, when it is one.
fn companion_of(
    classifiers: &dyn BackendClassifierSource,
    classifier: crate::types::Ty,
) -> Option<TypeName> {
    let class = classifier.non_null();
    if class.is_ty_param() {
        return None;
    }
    let fact = classifiers.classifier(class.obj_internal()?)?;
    fact.companion
        .as_ref()
        .map(|(_field, companion)| *companion)
}
