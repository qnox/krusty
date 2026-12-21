//! The marker interfaces kotlinc adds for a classifier's direct supertypes.
//!
//! After the declared interfaces, in both the interface table and the class `Signature`, kotlinc
//! adds, each once and in order of first appearance among the direct supertypes:
//! - `KMappedMarker`, or a mutable collection's `KMutableX`, for a Kotlin collection classifier.
//!   `TypeIntrinsics.isMutableList` and its siblings read them at run time, so a class without them
//!   is taken for a Java collection, which is always mutable.
//! - `SuspendFunction` for a suspend function type. The coroutine runtime reads it to tell a
//!   suspend function value from a plain `Function{N+1}`.

use krusty::ir::{IrClass, IrFile};
use krusty::jvm::classfile::ClassWriter;
use krusty::jvm::type_intrinsics::{collection_marker, SUSPEND_FUNCTION_MARKER};
use krusty::types::TyKind;

/// The markers in kotlinc's order: first appearance among the direct supertypes, each once.
pub(super) fn marker_interfaces(ir: &IrFile, class: &IrClass) -> Vec<&'static str> {
    let mut markers = Vec::new();
    for supertype in &class.supertypes {
        let Some(classifier) =
            krusty::libraries::function_classifiers::supertype_classifier(supertype.non_null())
                .obj_internal()
        else {
            continue;
        };
        let marker = if let Some(collection) = ir.mapped_collection(classifier) {
            collection_marker(collection)
        } else if krusty::libraries::function_classifiers::classifier(classifier)
            .is_some_and(|function| function.is_suspend() && !function.is_reflective())
        {
            SUSPEND_FUNCTION_MARKER
        } else {
            continue;
        };
        if !markers.contains(&marker) {
            markers.push(marker);
        }
    }
    markers
}

/// Add the classifier's declared interfaces and then its collection markers.
pub(super) fn add_interfaces(cw: &mut ClassWriter, ir: &IrFile, class: &IrClass) {
    for interface in declared_interfaces(class) {
        cw.add_interface(&interface);
    }
    for marker in marker_interfaces(ir, class) {
        cw.add_unmapped_interface(marker);
    }
}

/// The declared interfaces in source order. A function-type supertype is not a nominal interface of
/// the class; it stands at its written position as the function interface that realizes it
/// (`Function{N+1}` for a suspend one, `FunctionN` past 22 parameters).
fn declared_interfaces(class: &IrClass) -> Vec<String> {
    if !class
        .supertypes
        .iter()
        .any(|supertype| supertype.non_null().is_fun())
    {
        return class.interfaces.iter_rendered().collect();
    }
    class
        .supertypes
        .iter()
        .filter_map(|supertype| {
            let nominal = supertype.non_null();
            match nominal.kind() {
                TyKind::Fun(function) => {
                    Some(krusty::jvm::names::function_interface_internal_name(
                        function.params.len() + usize::from(function.suspend),
                    ))
                }
                _ => nominal
                    .obj_internal()
                    .filter(|classifier| class.interfaces.contains_name(*classifier))
                    .map(|classifier| classifier.render()),
            }
        })
        .collect()
}

/// A class `Signature` with synthetic collection/suspend markers appended without type mapping.
pub(super) struct ClassSignature {
    full: Option<String>,
    mapped_len: usize,
}

impl ClassSignature {
    pub(super) fn new(signature: Option<String>, ir: &IrFile, class: &IrClass) -> Self {
        let Some(mut full) = signature else {
            return Self {
                full: None,
                mapped_len: 0,
            };
        };
        let mapped_len = full.len();
        for marker in marker_interfaces(ir, class) {
            full.push('L');
            full.push_str(marker);
            full.push(';');
        }
        Self {
            full: Some(full),
            mapped_len,
        }
    }

    pub(super) fn full(&self) -> Option<&str> {
        self.full.as_deref()
    }

    pub(super) fn apply(&self, cw: &mut ClassWriter) {
        if let Some(full) = &self.full {
            cw.set_signature_with_mapped_prefix(full, self.mapped_len);
        }
    }
}
