//! The comparison facts checking records for `==` and subject `when` conditions.

use super::super::*;
use crate::types::TyKind;

/// Facts about built-in equality, keyed by the `==` expression or the `when` condition.
#[derive(Default)]
pub(crate) struct EqualityPlans {
    /// The types a `==` compares its smart-cast operands at, where they differ from the checked
    /// types.
    pub(crate) operand_types: HashMap<ExprId, [Ty; 2]>,
    /// Comparisons of a value held as a box: structural equality whatever scalar its bound names.
    pub(crate) boxed: HashSet<ExprId>,
}

impl Checker<'_> {
    /// Whether a value written as `written` and read as `read` is a non-null view of a type
    /// parameter whose bounds lead to a nullable builtin scalar (`T & Any` over `T : Double?`).
    /// kotlinc compares such a value by `equals`, never by the scalar's `==` or IEEE 754.
    pub(in crate::resolve) fn compares_as_box(&self, written: Ty, read: Ty) -> bool {
        if read.upper_bound_admits_null() {
            return false;
        }
        let mut ty = written;
        let mut visited = Vec::new();
        loop {
            match ty.kind() {
                TyKind::DefinitelyNotNull(inner)
                | TyKind::Nullable(inner)
                | TyKind::PlatformNullable(inner)
                    if inner.is_ty_param() =>
                {
                    ty = inner;
                }
                TyKind::TyParam(identity, _) | TyKind::Var(identity, _) => {
                    let Some(&bound) = self.declared_tparam_bounds(identity.as_str()).first()
                    else {
                        return false;
                    };
                    if visited.contains(&bound) {
                        return false;
                    }
                    visited.push(bound);
                    ty = bound;
                }
                _ => break,
            }
        }
        let scalar = ty.non_null().canonical_semantic();
        !visited.is_empty()
            && visited.last().is_some_and(|bound| bound.is_nullable())
            && scalar.is_builtin_scalar()
            && !scalar.is_unsigned()
    }
}

impl TypeInfo {
    /// Whether this `==` or `when` condition compares boxes.
    pub(crate) fn compares_boxes(&self, comparison: ExprId) -> bool {
        self.equality_plans.boxed.contains(&comparison)
    }
}
