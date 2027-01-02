//! The type a `val` takes from a smart-cast stable initializer.

use super::StablePathRead;
use crate::resolve::{Checker, CheckerScope, ExprId, Ty};

impl Checker<'_> {
    /// The declared type of a stable initializer whose smart cast narrowed it to `narrowed`.
    /// kotlinc stores such a `val` at the initializer's declared type and casts at each use
    /// (`val t = x` after `x is C` keeps `T`), so the local does not take the narrowed type.
    pub(in crate::resolve) fn smart_cast_initializer_declared_ty(
        &self,
        scope: &CheckerScope<'_>,
        init: ExprId,
        narrowed: Ty,
    ) -> Ty {
        self.smart_cast_declared_ty(scope, init, narrowed)
            .unwrap_or(narrowed.approximate_captures())
    }

    fn smart_cast_declared_ty(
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
                // A declared class that names a type variable (`Source<T>`) is kept by its
                // erased class: the narrowed subclass supplies the arguments.
                match declared.kind() {
                    crate::types::TyKind::Obj(class, _) if declared.mentions_ty_param() => {
                        Ty::obj_name(class)
                    }
                    _ => declared,
                },
            ))
        .then_some(declared)
    }

    /// Proves the narrowed type of a `val` that kept its initializer's declared type.
    pub(in crate::resolve) fn keep_smart_cast_local(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        flow_identity: u32,
        (declared, is_var): (Option<Ty>, bool),
        (bind, narrowed): (Ty, Ty),
    ) {
        let smart_cast_declared = declared.is_none() && !is_var && bind != narrowed;
        if smart_cast_declared && !bind.is_nullable() && bind != narrowed.approximate_captures() {
            self.local_properties
                .record_initializer_narrowing(flow_identity, bind);
            scope.narrow_local(name, Some(narrowed));
        }
    }
}
