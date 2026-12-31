//! Receivers a checked file knows to be instances of one exact class.
//!
//! Before a file's dependency facts are frozen, a target that asks for it
//! ([`crate::backend::Backend::calls_members_of_exact_receivers`]) has each local of an expanded
//! inline body declared at the one exact type it holds, and each call of a supertype's member on
//! a receiver of an exact class made of the member that class overrides it with. Which classes
//! nothing extends and which member overrides which are the frontend's facts: the classifier
//! declarations, and the overrides the checker recorded for each class the file names. The freeze
//! that follows finds the members now called as it does any the source called.

use crate::backend::{BackendClassifierSource, CheckedBackendClassifiers};
use crate::ir::IrFile;
use crate::kotlin_version::Quirk;
use crate::types::TypeName;

pub(super) fn call_own_members(ir: &mut IrFile, classifiers: &CheckedBackendClassifiers<'_>) {
    // Kotlin/Native keeps the box an erased local holds, which a program can tell from a new one.
    if ir
        .reference
        .has(Quirk::NativeLibraryLoopHandsOnTheBoxItRead)
    {
        return;
    }
    // A type that names a generic class without arguments (the `Array` an expanded body reads an
    // enum's `values()` as) says less than the declaration it would replace.
    let exact = |class: TypeName| {
        classifiers.classifier(class).is_some_and(|declaration| {
            declaration.kind == crate::libraries::TypeKind::Class
                && !declaration.is_extensible
                && !declaration.is_abstract
                && declaration.type_param_variances.is_empty()
        })
    };
    ir.type_inline_locals_by_what_they_hold(&exact);
    ir.call_members_of_exact_receivers(&exact);
}
