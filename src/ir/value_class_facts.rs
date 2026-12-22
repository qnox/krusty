//! The value classes an [`IrFile`] knows by name: its own declarations and the checked declarations
//! of other files and dependencies. These are semantic facts; how a target represents a value class
//! (for example the JVM's native unsigned carriers) is the target's own question.

use super::IrFile;
use crate::fx_hash::HashMap;
use crate::types::{Ty, TypeName};

/// What an [`IrFile`] knows by name about classifiers declared elsewhere: the value classes among
/// them, and the hierarchy of a library's class that no provider publishes.
#[derive(Clone, Debug, Default)]
pub(super) struct ExternalClassifierFacts {
    /// Each value class's declared underlying type.
    pub(super) value_classes: HashMap<TypeName, Ty>,
    /// The direct supertypes of each non-public class of a library that this file names but does
    /// not lower, as the library declares them (a class private to its file, used only as a type
    /// argument). A backend that carries a class by its ancestors reads the hierarchy here.
    library_local_supertypes: HashMap<TypeName, Box<[TypeName]>>,
}

impl IrFile {
    pub fn insert_external_value_class_name(&mut self, internal: TypeName, underlying: Ty) {
        if let Some(recorded) = self.external_classifiers.value_classes.get(&internal) {
            assert_eq!(
                *recorded, underlying,
                "checked providers disagreed about one value-class declaration"
            );
            return;
        }
        self.external_classifiers
            .value_classes
            .insert(internal, underlying);
    }

    /// Record the direct supertypes of `class`, a non-public class of a library that no provider
    /// publishes and this file does not lower.
    pub fn insert_library_local_class_supertypes(
        &mut self,
        class: TypeName,
        supertypes: Vec<TypeName>,
    ) {
        self.external_classifiers
            .library_local_supertypes
            .insert(class, supertypes.into_boxed_slice());
    }

    /// The direct supertypes recorded for the library-local class `class`.
    pub fn library_local_class_supertypes(&self, class: TypeName) -> Option<&[TypeName]> {
        self.external_classifiers
            .library_local_supertypes
            .get(&class)
            .map(|supertypes| &**supertypes)
    }

    /// Forget the underlying type recorded for the value class `internal`.
    pub fn remove_external_value_class_name(&mut self, internal: TypeName) {
        self.external_classifiers.value_classes.remove(&internal);
    }

    pub fn insert_external_value_class_declaration(
        &mut self,
        internal: TypeName,
        declaration: crate::types::DeclaredValueClass,
    ) {
        let recorded = self
            .external_value_class_declarations
            .entry(internal)
            .or_insert_with(|| declaration.clone());
        assert_eq!(
            *recorded, declaration,
            "checked providers disagreed about one value-class declaration"
        );
    }

    /// A value class declared elsewhere, as its provider published its declaration.
    pub fn external_value_class_declaration(
        &self,
        internal: TypeName,
    ) -> Option<&crate::types::DeclaredValueClass> {
        self.external_value_class_declarations.get(&internal)
    }

    pub fn external_value_class_name(&self, internal: TypeName) -> Option<&Ty> {
        self.external_classifiers.value_classes.get(&internal)
    }

    /// The underlying type each external value class declares.
    pub(super) fn external_value_class_underlying_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.external_classifiers.value_classes.values().copied()
    }

    pub fn has_external_value_class_name(&self, internal: TypeName) -> bool {
        self.external_value_class_name(internal).is_some()
    }

    /// Every value class this IR knows: the file's own and the external ones its checked facts name.
    pub fn value_class_names(&self) -> impl Iterator<Item = TypeName> + '_ {
        self.classes
            .iter()
            .filter(|class| class.is_value)
            .map(|class| class.fq_name)
            .chain(self.external_classifiers.value_classes.keys().copied())
    }

    /// Return a value class's declared, one-level underlying semantic type without making callers
    /// branch on whether the declaration belongs to this source file or external checked facts.
    pub fn value_class_underlying_name(&self, internal: TypeName) -> Option<Ty> {
        self.external_value_class_name(internal)
            .copied()
            .or_else(|| {
                self.classes
                    .iter()
                    .find(|class| class.is_value && class.fq_name == internal)
                    .and_then(|class| class.fields.first().map(|field| field.ty))
            })
    }

    /// Follow the exact source/external value-class facts already assembled in this IR to their
    /// terminal semantic underlying type.
    ///
    /// This is the narrow consumer contract for common passes and plugins. It does not select a
    /// target carrier, boxing policy, descriptor, or storage layout; those remain backend-owned.
    pub(crate) fn terminal_value_class_underlying(&self, ty: Ty) -> Option<Ty> {
        crate::value_classes::terminal_underlying(ty, &|classifier| {
            self.value_class_underlying_name(classifier)
        })
    }

    /// Whether `internal` names a value class — an in-IR (same-file) one OR an external/other-module one.
    /// The single name-keyed value-class test for the unified [`IrExpr::New`] (which no longer carries a
    /// same-file `ClassId` to branch on).
    pub fn is_value_class_name(&self, internal: TypeName) -> bool {
        self.classes
            .iter()
            .any(|c| c.is_value && c.fq_name == internal)
            || self.has_external_value_class_name(internal)
    }
}
