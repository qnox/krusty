//! The JVM carrier of every intersection type.
//!
//! kotlinc maps an intersection to the common supertype of its components: `BaseClass &
//! BaseInterface`, both declared `: Common`, is `Common` in a lambda parameter, a bridge and a
//! local. The type mapping itself reads no class hierarchy, so this pass reads it from the
//! checked classifiers, once, and records that supertype as the intersection's approximation.
//! The components stay, so checking, generic signatures and metadata still see the intersection.

use krusty::backend::{BackendClassifierSource, CheckedBackendClassifiers};
use krusty::ir::IrFile;
use krusty::types::{Ty, TyKind};

pub(super) fn realize(ir: &mut IrFile, classifiers: &CheckedBackendClassifiers<'_>) {
    ir.approximate_intersection_carriers(&|components| {
        let names = components
            .iter()
            .map(|component| match component.non_null().kind() {
                TyKind::Obj(name, _) => Some(name),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        classifiers
            .single_common_supertype(&names)
            .map(Ty::obj_name)
    });
}
