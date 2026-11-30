//! The classes a platform fragment may not redeclare when kotlinc-native compiles one session per
//! fragment (`-Xseparate-kmp-compilation`).
//!
//! kotlinc-native actualizes a common fragment's dependencies against the platform fragment's
//! module. When a class of the platform fragment redeclares one of a library a common fragment
//! names with `-Xfragment-dependency`, that actualization looks the platform module up in a map
//! that has no entry for it and the compiler crashes (KT-89466). A library only another library
//! reaches is not looked at, and the fragments compiled together build the program. Reproducing
//! kotlinc declines the redeclaration instead of linking it.

use crate::fx_hash::HashSet;
use crate::ir::IrFile;
use crate::types::TypeName;

use super::BackendClassifierSource;

/// The platform fragment's sources and the library modules the common fragments name, for one
/// separately compiled multiplatform unit.
#[derive(Clone, Debug, Default)]
pub struct SeparateActualization {
    platform_sources: HashSet<u32>,
    common_libraries: HashSet<String>,
}

/// A platform fragment's class that redeclares a class of a common fragment's library.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnactualizableRedeclaration {
    pub classifier: TypeName,
    /// The `unique_name` of the library module declaring the classifier a common fragment sees.
    pub library: String,
    /// The class declaration in the platform fragment's source.
    pub span: crate::diag::Span,
}

impl SeparateActualization {
    /// A unit whose platform fragment holds the sources `platform_sources` (by source index) and
    /// whose common fragments name the library modules `common_libraries` (by `unique_name`).
    pub fn new(
        platform_sources: impl IntoIterator<Item = u32>,
        common_libraries: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            platform_sources: platform_sources.into_iter().collect(),
            common_libraries: common_libraries.into_iter().collect(),
        }
    }

    /// Check that no class `ir`, the lowering of source `source`, declares redeclares a class of a
    /// library a common fragment names. A file of a common fragment has no such actualization.
    pub fn check_file(
        &self,
        source: u32,
        ir: &IrFile,
        classifiers: &dyn BackendClassifierSource,
    ) -> Result<(), UnactualizableRedeclaration> {
        if !self.platform_sources.contains(&source) {
            return Ok(());
        }
        for class in &ir.classes {
            if class.is_anonymous_object || class.is_local_class || !class.is_source_declared {
                continue;
            }
            let Some(library) = classifiers.redeclared_dependency_module(class.fq_name) else {
                continue;
            };
            if self.common_libraries.contains(&library) {
                let span = ir
                    .class_id_by_name(class.fq_name)
                    .and_then(|id| ir.class_diagnostic_span(id))
                    .expect("a source-declared class has its recorded declaration span");
                return Err(UnactualizableRedeclaration {
                    classifier: class.fq_name,
                    library,
                    span,
                });
            }
        }
        Ok(())
    }
}

impl UnactualizableRedeclaration {
    /// The diagnostic, naming the platform module kotlinc-native's crash names.
    pub fn message(&self, platform_module: &str) -> String {
        // Boundary conversion for a diagnostic.
        format!(
            "the platform fragment's class `{}` redeclares one of the library `{}`, which a common \
             fragment depends on: kotlinc-native cannot actualize it with \
             -Xseparate-kmp-compilation and fails with `Key Module <{platform_module}> is \
             missing in the map` (KT-89466)",
            self.classifier.render().replace('/', "."),
            self.library
        )
    }
}
