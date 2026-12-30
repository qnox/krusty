//! What one backend-boundary rewrite of common IR's identities replaces.

use super::{remapped_name, IntersectionCarrier};
use crate::fx_hash::HashMap;
use crate::types::{Ty, TypeName};

/// The identities a backend-boundary rewrite replaces throughout common IR: semantic classifier
/// identities become target physical ones, and a type-parameter occurrence takes the carrier bound
/// its target selected from the declaration. Both maps are exact and declaration-produced.
pub(crate) struct IdentityRemap<'a> {
    pub(super) classifiers: &'a HashMap<TypeName, TypeName>,
    pub(super) actualizing_expects: bool,
    /// Semantic type-parameter identity -> the bound its occurrences carry.
    pub(super) carriers: &'a HashMap<String, Ty>,
    /// Semantic type-parameter identity -> its declared nullable bound, restored beneath `& Any`.
    pub(super) narrowed: &'a HashMap<String, Ty>,
    /// The carrier a target erases an intersection of these components to, when its own
    /// approximation does not already name one.
    pub(super) intersections: Option<&'a IntersectionCarrier<'a>>,
}

impl<'a> IdentityRemap<'a> {
    pub(crate) fn classifiers(classifiers: &'a HashMap<TypeName, TypeName>) -> Self {
        static NO_CARRIERS: std::sync::OnceLock<HashMap<String, Ty>> = std::sync::OnceLock::new();
        Self {
            classifiers,
            actualizing_expects: false,
            carriers: NO_CARRIERS.get_or_init(HashMap::default),
            narrowed: NO_CARRIERS.get_or_init(HashMap::default),
            intersections: None,
        }
    }

    pub(crate) fn classifier(&self, classifier: TypeName) -> TypeName {
        remapped_name(classifier, self)
    }

    pub(super) fn carriers(carriers: &'a HashMap<String, Ty>) -> Self {
        static NO_NARROWED: std::sync::OnceLock<HashMap<String, Ty>> = std::sync::OnceLock::new();
        static NO_CLASSIFIERS: std::sync::OnceLock<HashMap<TypeName, TypeName>> =
            std::sync::OnceLock::new();
        Self {
            classifiers: NO_CLASSIFIERS.get_or_init(HashMap::default),
            actualizing_expects: false,
            carriers,
            narrowed: NO_NARROWED.get_or_init(HashMap::default),
            intersections: None,
        }
    }

    pub(super) fn intersection_carriers(carrier: &'a IntersectionCarrier<'a>) -> Self {
        static NO_CLASSIFIERS: std::sync::OnceLock<HashMap<TypeName, TypeName>> =
            std::sync::OnceLock::new();
        static NO_CARRIERS: std::sync::OnceLock<HashMap<String, Ty>> = std::sync::OnceLock::new();
        Self {
            classifiers: NO_CLASSIFIERS.get_or_init(HashMap::default),
            actualizing_expects: false,
            carriers: NO_CARRIERS.get_or_init(HashMap::default),
            narrowed: NO_CARRIERS.get_or_init(HashMap::default),
            intersections: Some(carrier),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        self.classifiers.is_empty()
            && self.carriers.is_empty()
            && self.narrowed.is_empty()
            && self.intersections.is_none()
    }
}

impl crate::ir::IrFile {
    /// Spell each occurrence of a listed type parameter that was narrowed to non-null as `T & Any`
    /// over its declared bound again, at a backend boundary that represents it by that bound.
    pub fn restore_definitely_non_null(&mut self, declared: &HashMap<String, Ty>) {
        static NO_CLASSIFIERS: std::sync::OnceLock<HashMap<TypeName, TypeName>> =
            std::sync::OnceLock::new();
        let mut remap = IdentityRemap::classifiers(NO_CLASSIFIERS.get_or_init(HashMap::default));
        remap.narrowed = declared;
        self.remap_identities(&remap);
    }
}
