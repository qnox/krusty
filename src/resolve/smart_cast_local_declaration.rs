//! The type a `val` takes from a smart-cast stable initializer.

use super::stable_path::StablePathRead;
use super::{Checker, CheckerScope, ExprId, Ty};

impl Checker<'_> {
    /// The declared type of a stable initializer whose smart cast narrowed it to `narrowed`.
    /// kotlinc stores such a `val` at the initializer's declared type and casts at each use
    /// (`val t = x` after `x is C` keeps `T`), so the local does not take the narrowed type.
    pub(super) fn smart_cast_initializer_declared_ty(
        &self,
        scope: &CheckerScope<'_>,
        init: ExprId,
        narrowed: Ty,
    ) -> Option<Ty> {
        if narrowed.is_nullable() || !narrowed.is_reference() {
            return None;
        }
        let path = self.flow_read_path(init)?;
        let declared = StablePathRead::new(self).declared_ty(scope, &path)?;
        (declared != narrowed
            && !declared.is_nullable()
            && declared.is_reference()
            && crate::assignable::is_subtype(
                &crate::assignable::TyCtx::new(),
                self,
                narrowed,
                declared,
            ))
        .then_some(declared)
    }

    /// Proves the narrowed type of a `val` that kept its initializer's declared type.
    pub(super) fn narrow_local_to_initializer_proof(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        narrowed: Ty,
    ) {
        scope.narrow_local(name, Some(narrowed));
    }
}
