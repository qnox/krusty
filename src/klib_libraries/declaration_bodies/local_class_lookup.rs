//! The classes a library keeps to itself, found for the module whose bodies name them.

use super::KlibDeclarationBodies;
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass};
use crate::metadata::klib_ir::KlibIrSignature;
use crate::types::TypeName;

impl KlibDeclarationBodies {
    /// The file-local class `module` itself serializes under `signature`.
    ///
    /// A file-local identity is meaningful only in the library that wrote it. Producer
    /// dependencies are not searched: the same file and slot in another library are a different
    /// declaration.
    pub(crate) fn module_local_class<'a>(
        &'a self,
        module: &str,
        signature: &KlibIrSignature,
    ) -> Option<(&'a KlibIrArena, &'a KlibIrClass)> {
        let library = *self.modules.get(module)?;
        self.libraries[library].local_class(signature)
    }

    /// The file-local declaration owner of a type named in `module`'s bodies whose serialized
    /// signature `wanted` accepts.
    #[cfg(test)]
    pub(crate) fn module_local_class_where(
        &self,
        module: &str,
        wanted: impl Fn(&KlibIrSignature) -> bool,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let library = *self.modules.get(module)?;
        self.libraries[library].local_class_where(wanted)
    }

    /// The publicly signed class `module` keeps to itself whose classifier is `name`.
    pub(crate) fn module_public_local_class_named(
        &self,
        module: &str,
        name: TypeName,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let library = *self.modules.get(module)?;
        self.libraries[library].public_local_class_named(name)
    }
}
