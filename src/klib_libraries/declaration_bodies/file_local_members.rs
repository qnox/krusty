//! The slots of a module's file-local functions, and the property a class private to its file
//! lists under one of them.

use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol};

use super::KlibDeclarationBodies;
use crate::libraries::KlibDependencyCallable;

/// Exact origin of a serialized body call in the producer's dependency graph.
pub(crate) enum KlibCalleeOrigin {
    Exact(KlibDependencyCallable),
    Missing,
    Ambiguous,
}

/// What one file-local function slot of a module declares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileLocalFunctionKind {
    /// A top-level function, or an accessor of a top-level property, private to its file.
    TopLevel,
    /// A member of a class its tree declares.
    ClassMember,
    /// No declaration of the module has the slot.
    Undeclared,
}

impl KlibDeclarationBodies {
    /// What the file-local function slot `file`/`slot` of `module` declares: a top-level function or
    /// accessor private to its file, or a member of a class its tree declares.
    pub(crate) fn file_local_function_kind(
        &self,
        module: &str,
        file: u32,
        slot: u32,
    ) -> FileLocalFunctionKind {
        let signature = KlibIrSignature::FileLocal { file, slot };
        let Some(&library) = self.modules.get(module) else {
            return FileLocalFunctionKind::Undeclared;
        };
        let library = &self.libraries[library];
        if library.file_private_function(&signature).is_some() {
            FileLocalFunctionKind::TopLevel
        } else if library
            .classes_declaring_function(&signature)
            .next()
            .is_some()
        {
            FileLocalFunctionKind::ClassMember
        } else {
            FileLocalFunctionKind::Undeclared
        }
    }

    /// The name of the property of a class private to its file that `module` serializes with the
    /// file-local `getter`: the one property the declaring class lists under `property`.
    pub(crate) fn file_local_member_property_name(
        &self,
        module: &str,
        property: &KlibIrSymbol,
        getter: &KlibIrSignature,
    ) -> Option<&str> {
        let library = *self.modules.get(module)?;
        let mut named = None;
        for (arena, class, _) in self.libraries[library].classes_declaring_function(getter) {
            for member in &class.members {
                let KlibIrMember::Property(declared) = member else {
                    continue;
                };
                let holds_getter = declared.base.symbol == *property
                    && declared
                        .getter
                        .is_some_and(|id| arena.function(id).base.symbol.signature == *getter);
                if holds_getter && named.replace(declared.name.as_str()).is_some() {
                    return None;
                }
            }
        }
        named
    }
}
