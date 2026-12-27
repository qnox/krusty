//! The role a class an inlined body constructs or loads plays in regeneration, as its class file
//! declares it.
//!
//! kotlinc decides by spelling (`isAnonymousClass`: a simple name ending in `$<number>`;
//! `isSamWrapper`: a name containing `$sam$`). The compiler's names are not identities, so the port
//! asks the class's declaration instead; for every class kotlinc writes, both answers agree.

use crate::jvm::inline::MethodBodies;
pub(crate) use crate::jvm::inline::RegeneratedClass;

/// Where the inliner learns the declared role of a class the body names.
pub trait ClassRoles {
    /// The role of `internal`, or `None` for a class the call site does not regenerate (including
    /// one whose class file is not available).
    fn regenerated_class(&self, internal: &str) -> Option<RegeneratedClass>;

    /// Whether `internal` is an anonymous object (`isAnonymousClass`).
    fn is_anonymous_object(&self, internal: &str) -> bool {
        self.regenerated_class(internal) == Some(RegeneratedClass::AnonymousObject)
    }

    /// Whether `internal` is regenerated at all (`isAnonymousClass || isSamWrapper`).
    fn is_regenerated(&self, internal: &str) -> bool {
        self.regenerated_class(internal).is_some()
    }

    /// Whether `internal` is a `$WhenMappings` class, as its class file declares it.
    fn is_when_mappings(&self, _internal: &str) -> bool {
        false
    }

    /// The class file of `internal`, which a copy regenerates in turn.
    fn class_file(&self, _internal: &str) -> Option<Vec<u8>> {
        None
    }

    /// Whether `internal` is left alone only because its spelling is a SAM wrapper's.
    fn is_spelled_as_sam_wrapper(&self, _internal: &str) -> bool {
        false
    }
}

/// The compiled classes the call site reads bodies from declare the classes those bodies name.
impl ClassRoles for &(dyn MethodBodies + '_) {
    fn regenerated_class(&self, internal: &str) -> Option<RegeneratedClass> {
        MethodBodies::regenerated_class(*self, internal)
    }

    fn is_when_mappings(&self, internal: &str) -> bool {
        MethodBodies::is_when_mappings(*self, internal)
    }

    fn class_file(&self, internal: &str) -> Option<Vec<u8>> {
        MethodBodies::class_file(*self, internal)
    }

    fn is_spelled_as_sam_wrapper(&self, internal: &str) -> bool {
        MethodBodies::is_spelled_as_sam_wrapper(*self, internal)
    }
}
