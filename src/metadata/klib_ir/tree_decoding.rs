//! Decoding whole declaration trees, bodies included, from a KLIB's serialized IR.
//!
//! [`read_declaration_trees`] reads every top-level declaration of every file and turns it into a
//! [`KlibIrDeclarationTree`]: the declaration, its members and every body below them, in one
//! arena. Decoding is total over the IR protobuf schema of Kotlin 2.4 and the pre-2.4 member-access
//! and operation layouts, so a library compiled by an older Kotlin decodes too. A field the schema
//! requires and the bytes lack, a reference to an absent table entry, or an unknown operation is
//! an error naming where it was found; nothing is skipped to make a body decode.
//!
//! The model in [`super::tree`] states what a tree keeps: every declaration and expression fact
//! except source coordinates.

use crate::fx_hash::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::klib::KlibArchive;

use super::symbols::{string, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind, SignatureTable};
use super::tree::{
    KlibIrAnnotation, KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrBranch, KlibIrCatch,
    KlibIrClass, KlibIrClassId, KlibIrDeclarationBase, KlibIrEnumEntry, KlibIrExpr, KlibIrExprId,
    KlibIrExprKind, KlibIrField, KlibIrFileEntry, KlibIrFunction, KlibIrFunctionId,
    KlibIrLocalDelegatedProperty, KlibIrLoop, KlibIrMember, KlibIrMemberAccess, KlibIrNullability,
    KlibIrParameter, KlibIrProperty, KlibIrStatement, KlibIrSyntheticBody, KlibIrType,
    KlibIrTypeAbbreviation, KlibIrTypeAbbreviationId, KlibIrTypeAlias, KlibIrTypeArgument,
    KlibIrTypeId, KlibIrTypeOperator, KlibIrTypeParameter, KlibIrValueClassRepresentation,
    KlibIrVarargElement, KlibIrVariable, KlibIrVariableId, KlibIrVariance,
};
use super::wire::{
    current_operation, declaration_index, entries, int32, lattice, message, packed_values,
    read_declaration_tree_tables, unique_bytes, unique_varint, WireField,
};
use super::{decode_literal, file_strings, KlibIrDecodeError};

const BODIES: &str = "bodies.knb";
const DECLARATIONS: &str = "irDeclarations.knd";
const FILE_ENTRIES: &str = "fileEntries.knf";
const FILES: &str = "files.knf";
const TYPES: &str = "types.knt";

/// Deepest expression or type nesting a body may have. Real bodies stay far below it; the bound
/// turns a corrupt, self-nesting message into an error instead of exhausting the stack.
const MAX_DEPTH: usize = 512;

/// One top-level declaration of a KLIB file and everything below it.
#[derive(Debug)]
pub struct KlibIrDeclarationTree {
    pub arena: KlibIrArena,
    pub declaration: KlibIrMember,
}

/// Every declaration tree of one KLIB, with its functions indexed by their linkable identity.
#[derive(Debug, Default)]
pub struct KlibIrModuleTrees {
    trees: Vec<KlibIrDeclarationTree>,
    /// The serialized file each tree of [`Self::trees`] is a top-level declaration of, by tree
    /// index: the file a file-local signature of that file names.
    files: Vec<u32>,
    /// The package each serialized file declares, by file index.
    packages: Vec<Vec<String>>,
    /// The ordinary file entry of each serialized file, by file index.
    source_files: Vec<Option<Arc<KlibIrFileEntry>>>,
    file_annotations: Vec<Vec<KlibIrSymbol>>,
    functions: HashMap<KlibIrSignature, (usize, KlibIrFunctionId)>,
    /// File-local functions, meaningful only inside this library.
    local_functions: HashMap<KlibIrSignature, (usize, KlibIrFunctionId)>,
    /// File-local classes, meaningful only inside this library.
    local_classes: HashMap<KlibIrSignature, (usize, KlibIrClassId)>,
    /// The container and id each file-local signature of this library serializes.
    file_local_origins: HashMap<KlibIrSignature, super::symbols::KlibFileLocalOrigin>,
    /// The public or accessor identity each file-private signature scopes to its file.
    file_private_identities:
        HashMap<KlibIrSignature, crate::metadata::id_signature::KlibDeclarationSignature>,
    classes: super::class_index::KlibIrClassIndex,
}

impl KlibIrModuleTrees {
    /// The decoded trees themselves, to rebuild a module from rewritten copies.
    #[cfg(test)]
    pub(crate) fn into_trees(self) -> Vec<KlibIrDeclarationTree> {
        self.trees
    }

    pub fn trees(&self) -> &[KlibIrDeclarationTree] {
        &self.trees
    }

    /// The function another module links to under `signature`, with the arena that owns it.
    /// Only public and public-accessor identities are indexed: a file-local identity has no
    /// meaning in another library, and is answered by [`Self::local_function`] for its own.
    pub fn function(&self, signature: &KlibIrSignature) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let (tree, function) = *self.functions.get(signature)?;
        let arena = &self.trees[tree].arena;
        Some((arena, arena.function(function)))
    }

    /// The public functions this library serializes with `@ExportForCppRuntime(symbol)` for a
    /// `symbol` of `symbols`, ordered by symbol and then by declaration.
    pub(crate) fn runtime_exports(&self, symbols: &HashSet<String>) -> Vec<&KlibIrSignature> {
        let mut found = self
            .functions
            .iter()
            .filter_map(|(signature, &(tree, function))| {
                let arena = &self.trees[tree].arena;
                let symbol =
                    crate::klib_libraries::runtime_export_symbol(arena, arena.function(function))?;
                symbols
                    .contains(symbol)
                    .then_some((symbol, tree, function, signature))
            })
            .collect::<Vec<_>>();
        found.sort_unstable_by_key(|&(symbol, tree, function, _)| (symbol, tree, function.index()));
        found
            .into_iter()
            .map(|(_, _, _, signature)| signature)
            .collect()
    }

    /// Annotation constructors of the ordinary serialized file owning this function.
    pub(crate) fn function_file_annotations(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<&[KlibIrSymbol]> {
        let functions = match signature {
            KlibIrSignature::FileLocal { .. } => &self.local_functions,
            _ => &self.functions,
        };
        let (tree, _) = *functions.get(signature)?;
        self.file_annotations
            .get(self.files[tree] as usize)
            .map(Vec::as_slice)
    }

    /// The exact property group declaring this getter. The getter is matched by its indexed
    /// declaration and occupied slot, not by the spelling of an accessor's function.
    pub(crate) fn property_declaring_getter(
        &self,
        getter: &crate::metadata::id_signature::KlibAccessorIdSignature,
    ) -> Option<(&KlibIrArena, &KlibIrProperty)> {
        let identity = KlibIrSignature::Accessor(getter.clone());
        let (tree, function) = *self.functions.get(&identity)?;
        let tree = &self.trees[tree];
        let group = KlibIrSignature::Public(getter.property().clone());
        let declares = |property: &KlibIrProperty| {
            property.base.symbol.kind == KlibIrSymbolKind::Property
                && property.base.symbol.signature == group
                && property.getter == Some(function)
        };
        if let KlibIrMember::Property(property) = &tree.declaration {
            return declares(property).then_some((&tree.arena, property));
        }
        let mut found = None;
        for (arena, class, declared) in self.classes_declaring_function(&identity) {
            if !std::ptr::eq(arena, &tree.arena)
                || !std::ptr::eq(declared, arena.function(function))
            {
                continue;
            }
            for member in &class.members {
                if let KlibIrMember::Property(property) = member {
                    if declares(property) && found.replace((arena, property)).is_some() {
                        return None;
                    }
                }
            }
        }
        found
    }

    /// The original source file of a function indexed under `signature`, including a prepared
    /// function whose body lives in the prepared component's synthetic file.
    pub fn function_source_file(&self, signature: &KlibIrSignature) -> Option<&KlibIrFileEntry> {
        let (tree, function) = *self
            .functions
            .get(signature)
            .or_else(|| self.local_functions.get(signature))?;
        let function = self.trees[tree].arena.function(function);
        function
            .prepared_inline_file
            .as_deref()
            .or_else(|| self.source_files.get(self.files[tree] as usize)?.as_deref())
    }

    /// The file-local function this library serializes under `signature`.
    pub(crate) fn local_function(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let (tree, function) = *self.local_functions.get(signature)?;
        let arena = &self.trees[tree].arena;
        Some((arena, arena.function(function)))
    }

    /// The top-level function private to its file that a body of this module calls under the
    /// file-local `signature`: the declaration of its own tree, or an accessor of the top-level
    /// property its tree declares, not a member or a local function.
    pub fn file_private_function(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let (tree, function) = *self.local_functions.get(signature)?;
        let tree = &self.trees[tree];
        tree.declaration
            .declares_top_level(function)
            .then(|| (&tree.arena, tree.arena.function(function)))
    }

    /// The exact function root declared under a file-local slot. Accessor slots and nested
    /// functions can also be file-local, but never declare a top-level host function.
    pub(crate) fn file_private_function_root(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let (tree, function) = *self.local_functions.get(signature)?;
        let tree = &self.trees[tree];
        matches!(tree.declaration, KlibIrMember::Function(root) if root == function)
            .then(|| (&tree.arena, tree.arena.function(function)))
    }

    /// The serialized file whose top-level declaration, or top-level property accessor, is the
    /// function this module serializes under `signature`. `None` for a member, a local function
    /// or a signature the module does not serialize.
    pub(crate) fn top_level_file(&self, signature: &KlibIrSignature) -> Option<u32> {
        let functions = match signature {
            KlibIrSignature::FileLocal { .. } => &self.local_functions,
            KlibIrSignature::Public(_)
            | KlibIrSignature::Accessor(_)
            | KlibIrSignature::TypeParameter { .. } => &self.functions,
        };
        let (tree, function) = *functions.get(signature)?;
        self.trees[tree]
            .declaration
            .declares_top_level(function)
            .then(|| self.files[tree])
    }

    /// The package segments of the serialized file `file` (`IrFile.fq_name`).
    pub(crate) fn file_package(&self, file: u32) -> Option<&[String]> {
        self.packages.get(file as usize).map(Vec::as_slice)
    }

    /// Every tree with the serialized file it is a top-level declaration of, in serialized order.
    pub(crate) fn trees_with_files(
        &self,
    ) -> impl Iterator<Item = (u32, &KlibIrDeclarationTree)> + '_ {
        self.files.iter().copied().zip(&self.trees)
    }

    /// The file-local class this library serializes under `signature`.
    pub(crate) fn local_class(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &super::tree::KlibIrClass)> {
        let (tree, class) = *self.local_classes.get(signature)?;
        let arena = &self.trees[tree].arena;
        Some((arena, arena.class(class)))
    }

    /// What the serialized file-local `signature` records beside its table slot.
    pub(crate) fn file_local_origin(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<&super::symbols::KlibFileLocalOrigin> {
        self.file_local_origins.get(signature)
    }

    /// The package of the class private to its file that this library serializes under the
    /// file-local `signature`, the names of the classes it is nested in, outermost first, and
    /// the class itself. A top-level class has no enclosing names. A class local to a body is
    /// not one.
    pub(crate) fn file_private_class(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&[String], Vec<&str>, &super::tree::KlibIrClass)> {
        let KlibIrSignature::FileLocal { file, .. } = signature else {
            return None;
        };
        let (tree, class) = *self.local_classes.get(signature)?;
        let tree = &self.trees[tree];
        let KlibIrMember::Class(top) = tree.declaration else {
            return None;
        };
        let mut enclosing = Vec::new();
        if !nested_class_path(&tree.arena, top, class, &mut enclosing) {
            return None;
        }
        let package = self.file_package(*file)?;
        Some((package, enclosing, tree.arena.class(class)))
    }

    /// The file-local signature of the one function this library serializes whose identity is
    /// `identity`: the declaration a fake override of that identity inherits. `None` when no
    /// function, or several, have it.
    pub(crate) fn file_private_function_signature(
        &self,
        identity: &crate::metadata::id_signature::KlibDeclarationSignature,
    ) -> Option<&KlibIrSignature> {
        let mut found = None;
        for (signature, scoped) in &self.file_private_identities {
            if scoped == identity
                && self.local_functions.contains_key(signature)
                && found.replace(signature).is_some()
            {
                return None;
            }
        }
        found
    }

    /// The identity the file-private `signature` (`Composite(File, Public)` or
    /// `Composite(File, Accessor)`) scopes to its file: the identity of a declaration private to
    /// its file, or of a member or property accessor of a class private to its file, including a
    /// fake override no declaration defines.
    pub(crate) fn file_private_identity(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<&crate::metadata::id_signature::KlibDeclarationSignature> {
        self.file_private_identities.get(signature)
    }

    /// The class private to the serialized file `file` whose file-private identity has the paths
    /// `path`. `None` unless exactly one class has them.
    pub(crate) fn file_private_class_at(
        &self,
        file: u32,
        path: &crate::metadata::id_signature::KlibDeclarationPath,
    ) -> Option<(&KlibIrArena, &super::tree::KlibIrClass)> {
        let mut found = None;
        for (signature, &(tree, class)) in &self.local_classes {
            if !matches!(signature, KlibIrSignature::FileLocal { file: owner, .. } if *owner == file)
                || self
                    .file_private_identities
                    .get(signature)
                    .is_none_or(|identity| {
                        !matches!(
                            identity,
                            crate::metadata::id_signature::KlibDeclarationSignature::Public(class)
                                if class.declaration_path() == *path
                        )
                    })
            {
                continue;
            }
            let arena = &self.trees[tree].arena;
            if found.replace((arena, arena.class(class))).is_some() {
                return None;
            }
        }
        found
    }

    /// Every file-local class this library serializes, with the arena that owns it.
    pub(crate) fn local_classes(
        &self,
    ) -> impl Iterator<Item = (&KlibIrArena, &super::tree::KlibIrClass)> {
        self.local_classes.values().map(|&(tree, class)| {
            let arena = &self.trees[tree].arena;
            (arena, arena.class(class))
        })
    }

    /// Every class serialized under `signature`, including enum-entry classes and the classes
    /// nested in them.
    pub(crate) fn classes_with_signature(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.classes
            .with_signature(signature)
            .iter()
            .map(|at| self.class_at(*at))
    }

    /// Every class that directly declares a function, constructor or property accessor under
    /// `signature`, with that function.
    pub(crate) fn classes_declaring_function(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass, &KlibIrFunction)> {
        self.classes
            .declaring_function(signature)
            .iter()
            .map(|&(at, function)| {
                let (arena, class) = self.class_at(at);
                (arena, class, arena.function(function))
            })
    }

    /// Every class that directly declares the enum entry `signature`.
    pub(crate) fn classes_declaring_enum_entry(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.classes
            .declaring_enum_entry(signature)
            .iter()
            .map(|at| self.class_at(*at))
    }

    /// Every public class, outside enum entries, whose paths are `member`'s owner path
    /// ([`KlibPublicIdSignature::owner_path`]).
    pub(crate) fn classes_owning_member(
        &self,
        member: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.classes
            .owning_member(member)
            .iter()
            .map(|at| self.class_at(*at))
    }

    /// Every public class, outside enum entries, serialized under `class`'s package and
    /// declaration paths. The caller checks the rest of the identity.
    pub(crate) fn classes_at_path(
        &self,
        class: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.classes
            .at_path(class)
            .iter()
            .map(|at| self.class_at(*at))
    }

    fn class_at(&self, at: super::class_index::ClassAt) -> (&KlibIrArena, &KlibIrClass) {
        let arena = &self.trees[at.tree].arena;
        (arena, arena.class(at.class))
    }

    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// The linkable identity of every function [`Self::function`] answers for.
    pub fn function_signatures(&self) -> impl Iterator<Item = &KlibIrSignature> {
        self.functions.keys()
    }

    /// Every function declaration together with the arena that owns its types and annotations.
    ///
    /// Unlike [`Self::function`], this includes file-local declarations. Consumers must retain the
    /// declaration's serialized signature rather than attempting to publish it by source name.
    pub(crate) fn all_functions(&self) -> impl Iterator<Item = (&KlibIrArena, &KlibIrFunction)> {
        self.trees.iter().flat_map(|tree| {
            tree.arena
                .functions
                .iter()
                .map(move |function| (&tree.arena, function))
        })
    }

    /// The function declarations of each serialized declaration tree, a top-level declaration with
    /// every function nested in it, together with the arena that owns them.
    pub(crate) fn functions_by_tree(
        &self,
    ) -> impl Iterator<Item = (&KlibIrArena, &[KlibIrFunction])> {
        self.trees
            .iter()
            .map(|tree| (&tree.arena, tree.arena.functions.as_slice()))
    }

    /// Index trees built by hand, as decoding indexes the trees it reads.
    #[cfg(test)]
    pub(crate) fn from_trees(trees: Vec<KlibIrDeclarationTree>) -> Result<Self, KlibIrDecodeError> {
        let mut module = Self {
            files: vec![0; trees.len()],
            trees,
            ..Self::default()
        };
        module.index()?;
        module.classes = super::class_index::KlibIrClassIndex::of(&module.trees);
        Ok(module)
    }

    fn index(&mut self) -> Result<(), KlibIrDecodeError> {
        for (tree_index, tree) in self.trees.iter().enumerate() {
            for (function_index, function) in tree.arena.functions.iter().enumerate() {
                let id = KlibIrFunctionId(u32::try_from(function_index).expect("arena fits u32"));
                let functions = if matches!(
                    function.base.symbol.signature,
                    KlibIrSignature::FileLocal { .. }
                ) {
                    &mut self.local_functions
                } else {
                    &mut self.functions
                };
                if let Some((previous, _)) =
                    functions.insert(function.base.symbol.signature.clone(), (tree_index, id))
                {
                    return Err(KlibIrDecodeError::malformed(
                        DECLARATIONS,
                        0,
                        format!(
                            "declaration trees {previous} and {tree_index} both define {:?}",
                            function.base.symbol.signature
                        ),
                    ));
                }
            }
            for (class_index, class) in tree.arena.classes.iter().enumerate() {
                if class.base.symbol.kind != KlibIrSymbolKind::Class
                    || !matches!(
                        class.base.symbol.signature,
                        KlibIrSignature::FileLocal { .. }
                    )
                {
                    continue;
                }
                let id = KlibIrClassId(u32::try_from(class_index).expect("arena fits u32"));
                if let Some((previous, _)) = self
                    .local_classes
                    .insert(class.base.symbol.signature.clone(), (tree_index, id))
                {
                    return Err(KlibIrDecodeError::malformed(
                        DECLARATIONS,
                        0,
                        format!(
                            "declaration trees {previous} and {tree_index} both define {:?}",
                            class.base.symbol.signature
                        ),
                    ));
                }
            }
        }
        self.index_private_classes()
    }

    /// A class nested in a private class, or private itself, is linkable only by the bodies of
    /// the library that declares it, as a file-local class is: no consumer names it, and no
    /// provider publishes it. It is indexed with the file-local declarations, together with its
    /// constructors and members, under the public signatures it serializes.
    fn index_private_classes(&mut self) -> Result<(), KlibIrDecodeError> {
        let mut classes = Vec::new();
        let mut functions = Vec::new();
        for (tree_index, tree) in self.trees.iter().enumerate() {
            let mut pending = vec![(&tree.declaration, false)];
            while let Some((member, enclosing_private)) = pending.pop() {
                let KlibIrMember::Class(id) = member else {
                    continue;
                };
                let class = tree.arena.class(*id);
                let private = enclosing_private
                    || crate::metadata::semantic::declaration_visibility(class.base.flags)
                        == crate::types::Visibility::Private;
                pending.extend(class.members.iter().map(|member| (member, private)));
                if !private
                    || class.base.symbol.kind != KlibIrSymbolKind::Class
                    || !matches!(class.base.symbol.signature, KlibIrSignature::Public(_))
                {
                    continue;
                }
                classes.push((class.base.symbol.signature.clone(), (tree_index, *id)));
                for member in &class.members {
                    let ids = match member {
                        KlibIrMember::Function(id) => vec![*id],
                        KlibIrMember::Property(property) => {
                            property.getter.into_iter().chain(property.setter).collect()
                        }
                        _ => Vec::new(),
                    };
                    for id in ids {
                        let signature = &tree.arena.function(id).base.symbol.signature;
                        // A file-local member is already indexed by its own signature.
                        if !matches!(signature, KlibIrSignature::FileLocal { .. }) {
                            functions.push((signature.clone(), (tree_index, id)));
                        }
                    }
                }
            }
        }
        for (signature, entry) in classes {
            if let Some((previous, _)) = self.local_classes.insert(signature.clone(), entry) {
                return Err(duplicate(previous, entry.0, &signature));
            }
        }
        for (signature, entry) in functions {
            if let Some((previous, _)) = self.local_functions.insert(signature.clone(), entry) {
                return Err(duplicate(previous, entry.0, &signature));
            }
        }
        Ok(())
    }

    fn remap_prepared_root(
        &mut self,
        tree: usize,
        function: KlibIrFunctionId,
        identity: KlibIrSignature,
    ) -> Result<(), KlibIrDecodeError> {
        let serialized = self.trees[tree]
            .arena
            .function(function)
            .base
            .symbol
            .signature
            .clone();
        if self.functions.get(&serialized) == Some(&(tree, function)) {
            self.functions.remove(&serialized);
        }
        if let Some((previous, _)) = self.functions.insert(identity.clone(), (tree, function)) {
            return Err(KlibIrDecodeError::malformed(
                DECLARATIONS,
                0,
                format!("declaration trees {previous} and {tree} both define {identity:?}"),
            ));
        }
        Ok(())
    }
}

fn duplicate(previous: usize, tree: usize, signature: &KlibIrSignature) -> KlibIrDecodeError {
    KlibIrDecodeError::malformed(
        DECLARATIONS,
        0,
        format!("declaration trees {previous} and {tree} both define {signature:?}"),
    )
}

/// Decode every top-level declaration tree a KLIB serializes.
pub fn read_declaration_trees(
    archive: &KlibArchive,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    read_declaration_trees_where(archive, |_| true)
}

/// Decode Kotlin 2.4's standard prepared-inline-function component.
pub fn read_inlinable_declaration_trees(
    archive: &KlibArchive,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    read_declaration_trees_from(archive, true, |_| true)
}

/// Decode only the prepared inline declarations whose exact identity `keep` accepts. Rejected
/// declarations cost only reading their top-level identity; their types, members and bodies are
/// never decoded.
pub fn read_inlinable_declaration_trees_where(
    archive: &KlibArchive,
    mut keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    read_declaration_trees_from(archive, true, &mut keep)
}

/// Decode the top-level declaration trees whose own identity `keep` accepts. A declaration that is
/// left out costs only reading its identity; its members and bodies are never decoded.
pub fn read_declaration_trees_where(
    archive: &KlibArchive,
    mut keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    read_declaration_trees_from(archive, false, &mut keep)
}

fn read_declaration_trees_from(
    archive: &KlibArchive,
    inlinable: bool,
    keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    crate::wide_stack::on_wide_stack(|| decode_declaration_trees(archive, inlinable, keep))
}

fn decode_declaration_trees(
    archive: &KlibArchive,
    inlinable: bool,
    mut keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    let super::wire::DeclarationTreeTables {
        files,
        strings,
        signatures,
        declarations,
        bodies,
        types,
        file_entries,
    } = read_declaration_tree_tables(archive, inlinable)?;
    let expected = files.len();

    let mut module = KlibIrModuleTrees::default();
    let mut prepared_roots = Vec::new();
    for index in 0..expected {
        let strings = file_strings(&strings[index])?;
        let signature_entries = entries(&signatures[index], "signatures.knt")?;
        let signatures = if inlinable {
            SignatureTable::prepared_inline(
                u32::try_from(index).expect("file count fits u32"),
                &signature_entries,
                &strings,
            )
        } else {
            SignatureTable::new(
                u32::try_from(index).expect("file count fits u32"),
                &signature_entries,
                &strings,
            )
        };
        let mut file = FileTables {
            strings: &strings,
            signatures,
            types: entries(&types[index], TYPES)?,
            bodies: entries(&bodies[index], BODIES)?,
            file_entries: FileEntryTable {
                encoded: file_entries
                    .as_ref()
                    .map(|tables| entries(&tables[index], FILE_ENTRIES))
                    .transpose()?,
                ..FileEntryTable::default()
            },
        };
        let ir_file = ir_file_header(&mut file, &files[index])?;
        module.packages.push(ir_file.package);
        module.file_annotations.push(ir_file.annotations);
        module
            .source_files
            .push(if inlinable { None } else { ir_file.source });
        let declarations = declaration_index(&declarations[index])?;
        for id in ir_file.declarations {
            let bytes = declarations.get(&id).ok_or_else(|| {
                KlibIrDecodeError::malformed(
                    FILES,
                    0,
                    format!("references absent declaration id {id}"),
                )
            })?;
            let msg = Msg::parse(bytes, 0, DECLARATIONS)?;
            // A prepared declaration table is keyed by the original public identity, while the
            // copied function's own symbol is a private Composite(File, Public) identity. The
            // table key is therefore both the filter input and the provider's external join key.
            let table_identity = inlinable
                .then(|| file.signatures.declaration_identity(id))
                .transpose()?;
            let identity = match &table_identity {
                Some(identity) => identity.clone(),
                None => top_level_signature(&mut file, &msg)?,
            };
            if !keep(&identity) {
                continue;
            }
            let mut decoder = TreeDecoder::new(&mut file);
            let declaration = decoder.member(&msg)?;
            let tree = module.trees.len();
            if let (Some(identity), KlibIrMember::Function(function)) =
                (table_identity, &declaration)
            {
                prepared_roots.push((tree, *function, identity));
            }
            module.trees.push(KlibIrDeclarationTree {
                arena: decoder.into_arena(),
                declaration,
            });
            module
                .files
                .push(u32::try_from(index).expect("file count fits u32"));
        }
        module
            .file_local_origins
            .extend(file.signatures.take_origins());
        module
            .file_private_identities
            .extend(file.signatures.take_file_private_identities());
    }
    module.index()?;
    for (tree, function, identity) in prepared_roots {
        module.remap_prepared_root(tree, function, identity)?;
    }
    module.classes = super::class_index::KlibIrClassIndex::of(&module.trees);
    module.trees.shrink_to_fit();
    module.files.shrink_to_fit();
    Ok(module)
}

#[derive(Debug)]
struct IrFileHeader {
    declarations: Vec<u64>,
    package: Vec<String>,
    source: Option<Arc<KlibIrFileEntry>>,
    annotations: Vec<KlibIrSymbol>,
}

/// The declaration ids, package and provenance of an `IrFile`. Older inputs can omit the source
/// entry, but an entry id must resolve in this file's `fileEntries.knf` table.
fn ir_file_header(
    file: &mut FileTables<'_>,
    bytes: &[u8],
) -> Result<IrFileHeader, KlibIrDecodeError> {
    let ir_file = Msg::parse(bytes, 0, FILES)?;
    let mut decoder = TreeDecoder::new(file);
    let source = decoder.file_reference(&ir_file, 2, 7)?;
    let package = ir_file
        .packed(3, "file package")?
        .into_iter()
        .map(|segment| decoder.string(segment, "file package"))
        .collect::<Result<_, _>>()?;
    let annotations = ir_file
        .messages(4, "file annotation")?
        .iter()
        .map(|annotation| decoder.required_symbol(annotation, 1, "file annotation constructor"))
        .collect::<Result<_, _>>()?;
    Ok(IrFileHeader {
        annotations,
        declarations: ir_file.packed(1, "declaration ids")?,
        package,
        source,
    })
}

/// The identity of the declaration `msg` serializes, read from its base without decoding the rest.
fn top_level_signature(
    file: &mut FileTables<'_>,
    msg: &Msg<'_>,
) -> Result<KlibIrSignature, KlibIrDecodeError> {
    let (kind, declaration) = msg
        .oneof(1..=12, "IrDeclaration")?
        .ok_or_else(|| msg.error("declaration is empty"))?;
    // A constructor or function nests its declaration base inside its function base.
    let declaration = match kind {
        3 | 6 => declaration.required(1, "function base")?,
        _ => declaration,
    };
    let base = declaration.required(1, "declaration base")?;
    let code = base.required_varint(1, "declaration symbol")?;
    Ok(file.signatures.symbol(code)?.signature)
}

struct FileTables<'a> {
    strings: &'a [String],
    signatures: SignatureTable<'a>,
    types: Vec<&'a [u8]>,
    bodies: Vec<&'a [u8]>,
    file_entries: FileEntryTable<'a>,
}

#[derive(Default)]
struct FileEntryTable<'a> {
    /// Present for prepared inline IR and for ordinary IR that records file-entry provenance.
    encoded: Option<Vec<&'a [u8]>>,
    /// A file entry can be referenced by many inlined blocks in the same file.
    decoded: HashMap<u32, Arc<KlibIrFileEntry>>,
}

/// One decoded protobuf message and where it sits, for exact error offsets.
struct Msg<'a> {
    fields: Vec<WireField<'a>>,
    offset: usize,
    entry: &'static str,
}

impl<'a> Msg<'a> {
    fn parse(
        bytes: &'a [u8],
        offset: usize,
        entry: &'static str,
    ) -> Result<Self, KlibIrDecodeError> {
        Ok(Self {
            fields: message(bytes, entry, offset)?,
            offset,
            entry,
        })
    }

    fn error(&self, detail: impl Into<String>) -> KlibIrDecodeError {
        KlibIrDecodeError::malformed(self.entry, self.offset, detail)
    }

    fn message(&self, number: u64, context: &str) -> Result<Option<Msg<'a>>, KlibIrDecodeError> {
        unique_bytes(&self.fields, number, context, self.entry)?
            .map(|field| Msg::parse(field.value, field.value_offset, self.entry))
            .transpose()
    }

    fn required(&self, number: u64, context: &str) -> Result<Msg<'a>, KlibIrDecodeError> {
        self.message(number, context)?
            .ok_or_else(|| self.error(format!("missing {context}")))
    }

    fn messages(&self, number: u64, context: &str) -> Result<Vec<Msg<'a>>, KlibIrDecodeError> {
        self.fields
            .iter()
            .filter(|field| field.number == number)
            .map(|field| {
                Msg::parse(
                    field.bytes(context, self.entry)?,
                    field.value_offset,
                    self.entry,
                )
            })
            .collect()
    }

    fn varint(&self, number: u64, context: &str) -> Result<Option<u64>, KlibIrDecodeError> {
        unique_varint(&self.fields, number, context, self.entry)
    }

    fn required_varint(&self, number: u64, context: &str) -> Result<u64, KlibIrDecodeError> {
        self.varint(number, context)?
            .ok_or_else(|| self.error(format!("missing {context}")))
    }

    fn packed(&self, number: u64, context: &str) -> Result<Vec<u64>, KlibIrDecodeError> {
        packed_values(&self.fields, number, self.entry, context)
    }

    /// The one field of a `oneof` whose numbers are `numbers`, as a message.
    fn oneof(
        &self,
        numbers: RangeInclusive<u64>,
        context: &str,
    ) -> Result<Option<(u64, Msg<'a>)>, KlibIrDecodeError> {
        let mut found = None;
        for field in self
            .fields
            .iter()
            .filter(|field| numbers.contains(&field.number))
        {
            let value = Msg::parse(
                field.bytes(context, self.entry)?,
                field.value_offset,
                self.entry,
            )?;
            if found.replace((field.number, value)).is_some() {
                return Err(KlibIrDecodeError::malformed(
                    self.entry,
                    field.offset,
                    format!("{context} has more than one alternative"),
                ));
            }
        }
        Ok(found)
    }
}

/// Decodes one top-level declaration into a fresh arena.
struct TreeDecoder<'t, 'a> {
    file: &'t mut FileTables<'a>,
    arena: KlibIrArena,
    types: HashMap<usize, Option<KlibIrTypeId>>,
    depth: usize,
}

impl<'t, 'a> TreeDecoder<'t, 'a> {
    fn new(file: &'t mut FileTables<'a>) -> Self {
        Self {
            file,
            arena: KlibIrArena::default(),
            types: HashMap::default(),
            depth: 0,
        }
    }

    /// The finished arena, without the spare capacity growing it left. A decoded tree stays
    /// resident for as long as its archive's trees are shared, so slack would outlive the decode.
    fn into_arena(self) -> KlibIrArena {
        let mut arena = self.arena;
        arena.exprs.shrink_to_fit();
        arena.types.shrink_to_fit();
        arena.functions.shrink_to_fit();
        arena.classes.shrink_to_fit();
        arena.variables.shrink_to_fit();
        arena.abbreviations.shrink_to_fit();
        arena
    }

    /// Run `decode` one nesting level deeper. The level is released on every exit, error or not.
    fn nested<T>(
        &mut self,
        at: &Msg<'_>,
        decode: impl FnOnce(&mut Self) -> Result<T, KlibIrDecodeError>,
    ) -> Result<T, KlibIrDecodeError> {
        if self.depth >= MAX_DEPTH {
            return Err(at.error(format!("nesting exceeds {MAX_DEPTH} levels")));
        }
        self.depth += 1;
        // The serialized nesting limit applies even on an embedder's small initial stack.
        let result = crate::wide_stack::on_wide_stack(|| decode(self));
        self.depth -= 1;
        result
    }

    fn string(&self, index: u64, context: &str) -> Result<String, KlibIrDecodeError> {
        string(self.file.strings, index, context)
    }

    fn optional_string(
        &self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<Option<String>, KlibIrDecodeError> {
        msg.varint(number, context)?
            .map(|index| self.string(index, context))
            .transpose()
    }

    fn symbol(&mut self, code: u64) -> Result<KlibIrSymbol, KlibIrDecodeError> {
        self.file.signatures.symbol(code)
    }

    fn required_symbol(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<KlibIrSymbol, KlibIrDecodeError> {
        let code = msg.required_varint(number, context)?;
        self.symbol(code)
    }

    fn optional_symbol(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<Option<KlibIrSymbol>, KlibIrDecodeError> {
        msg.varint(number, context)?
            .map(|code| self.symbol(code))
            .transpose()
    }

    // ---- types ------------------------------------------------------------------------------

    fn ty(&mut self, raw: u64) -> Result<KlibIrTypeId, KlibIrDecodeError> {
        let index = usize::try_from(raw)
            .ok()
            .filter(|index| *index < self.file.types.len())
            .ok_or_else(|| {
                KlibIrDecodeError::malformed(TYPES, 0, format!("references absent type {raw}"))
            })?;
        match self.types.get(&index) {
            Some(Some(id)) => return Ok(*id),
            Some(None) => {
                return Err(KlibIrDecodeError::malformed(
                    TYPES,
                    0,
                    format!("type {index} contains itself"),
                ))
            }
            None => {}
        }
        let msg = Msg::parse(self.file.types[index], 0, TYPES)?;
        self.types.insert(index, None);
        let ty = self.nested(&msg, |decoder| decoder.decode_type(&msg));
        let ty = match ty {
            Ok(ty) => ty,
            Err(error) => {
                self.types.remove(&index);
                return Err(error);
            }
        };
        let id = KlibIrTypeId(u32::try_from(self.arena.types.len()).expect("arena fits u32"));
        self.arena.types.push(ty);
        self.types.insert(index, Some(id));
        Ok(id)
    }

    fn decode_type(&mut self, msg: &Msg<'_>) -> Result<KlibIrType, KlibIrDecodeError> {
        let (kind, ty) = msg
            .oneof(1..=5, "IrType kind")?
            .ok_or_else(|| msg.error("IrType has no kind"))?;
        Ok(match kind {
            1 | 5 => {
                let classifier = self.required_symbol(&ty, 2, "type classifier")?;
                let nullability = if kind == 1 {
                    match ty.required_varint(3, "has_question_mark")? {
                        0 => KlibIrNullability::NotSpecified,
                        _ => KlibIrNullability::MarkedNullable,
                    }
                } else {
                    match ty.varint(3, "type nullability")?.unwrap_or(1) {
                        0 => KlibIrNullability::MarkedNullable,
                        1 => KlibIrNullability::NotSpecified,
                        2 => KlibIrNullability::DefinitelyNotNull,
                        other => return Err(ty.error(format!("unknown nullability {other}"))),
                    }
                };
                let arguments = self.type_arguments(&ty, 4)?;
                let annotations = self.annotations(&ty, 1)?;
                let abbreviation = ty
                    .message(5, "type abbreviation")?
                    .map(|abbreviation| self.type_abbreviation(&abbreviation))
                    .transpose()?;
                KlibIrType::Simple {
                    classifier,
                    nullability,
                    arguments,
                    annotations,
                    abbreviation,
                }
            }
            2 => KlibIrType::Dynamic {
                annotations: self.annotations(&ty, 1)?,
            },
            3 => KlibIrType::Error {
                annotations: self.annotations(&ty, 1)?,
            },
            4 => match ty.packed(1, "definitely-not-null operand")?.as_slice() {
                [operand] => KlibIrType::DefinitelyNotNull(self.ty(*operand)?),
                operands => {
                    return Err(ty.error(format!(
                        "definitely-not-null type has {} operands",
                        operands.len()
                    )))
                }
            },
            _ => unreachable!("the oneof range is 1..=5"),
        })
    }

    /// Packed type arguments: 0 is a star, otherwise `(type index << 2) | (variance + 1)`.
    fn type_arguments(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
    ) -> Result<Vec<KlibIrTypeArgument>, KlibIrDecodeError> {
        let mut arguments = Vec::new();
        for code in msg.packed(number, "type argument")? {
            arguments.push(if code == 0 {
                KlibIrTypeArgument::Star
            } else {
                let variance = match code & 3 {
                    1 => KlibIrVariance::Invariant,
                    2 => KlibIrVariance::In,
                    3 => KlibIrVariance::Out,
                    _ => return Err(msg.error("type argument has no variance")),
                };
                KlibIrTypeArgument::Type {
                    variance,
                    ty: self.ty(code >> 2)?,
                }
            });
        }
        Ok(arguments)
    }

    fn type_abbreviation(
        &mut self,
        msg: &Msg<'_>,
    ) -> Result<KlibIrTypeAbbreviationId, KlibIrDecodeError> {
        let abbreviation = KlibIrTypeAbbreviation {
            type_alias: self.required_symbol(msg, 2, "abbreviated type alias")?,
            marked_nullable: msg.required_varint(3, "abbreviation has_question_mark")? != 0,
            arguments: self.type_arguments(msg, 4)?,
            annotations: self.annotations(msg, 1)?,
        };
        let id = KlibIrTypeAbbreviationId(
            u32::try_from(self.arena.abbreviations.len()).expect("arena fits u32"),
        );
        self.arena.abbreviations.push(abbreviation);
        Ok(id)
    }

    fn optional_type(
        &mut self,
        raw: Option<u64>,
    ) -> Result<Option<KlibIrTypeId>, KlibIrDecodeError> {
        match raw.map(int32) {
            None => Ok(None),
            Some(index) if index < 0 => Ok(None),
            Some(index) => self.ty(index as u64).map(Some),
        }
    }

    // ---- table entries ----------------------------------------------------------------------

    fn body_entry(&self, raw: u64, context: &str) -> Result<Msg<'a>, KlibIrDecodeError> {
        let bytes = usize::try_from(raw)
            .ok()
            .and_then(|index| self.file.bodies.get(index))
            .ok_or_else(|| {
                KlibIrDecodeError::malformed(
                    BODIES,
                    0,
                    format!("{context} references absent body {raw}"),
                )
            })?;
        Msg::parse(bytes, 0, BODIES)
    }

    fn expression_entry(
        &mut self,
        raw: u64,
        context: &str,
    ) -> Result<KlibIrExprId, KlibIrDecodeError> {
        let msg = self.body_entry(raw, context)?;
        self.expression(&msg)
    }

    fn statement_body_entry(
        &mut self,
        raw: u64,
        context: &str,
    ) -> Result<KlibIrBody, KlibIrDecodeError> {
        let msg = self.body_entry(raw, context)?;
        let (kind, body) = msg
            .oneof(2..=7, "body statement")?
            .ok_or_else(|| msg.error(format!("{context} is not a statement")))?;
        match kind {
            4 => Ok(KlibIrBody::Block(self.statements(&body, 1)?)),
            7 => Ok(KlibIrBody::Synthetic(
                match body.required_varint(1, "synthetic body kind")? {
                    1 => KlibIrSyntheticBody::EnumValues,
                    2 => KlibIrSyntheticBody::EnumValueOf,
                    3 => KlibIrSyntheticBody::EnumEntries,
                    other => return Err(body.error(format!("unknown synthetic body {other}"))),
                },
            )),
            _ => Err(body.error(format!("{context} is statement kind {kind}, not a body"))),
        }
    }

    // ---- expressions ------------------------------------------------------------------------

    fn push(&mut self, ty: Option<KlibIrTypeId>, kind: KlibIrExprKind) -> KlibIrExprId {
        let id = KlibIrExprId(u32::try_from(self.arena.exprs.len()).expect("arena fits u32"));
        self.arena.exprs.push(KlibIrExpr { ty, kind });
        id
    }

    fn expression(&mut self, msg: &Msg<'_>) -> Result<KlibIrExprId, KlibIrDecodeError> {
        self.nested(msg, |decoder| decoder.nested_expression(msg))
    }

    fn nested_expression(&mut self, msg: &Msg<'_>) -> Result<KlibIrExprId, KlibIrDecodeError> {
        let ty = self.optional_type(msg.varint(2, "expression type")?)?;
        let current = msg.oneof(5..=44, "IrExpression operation")?;
        let legacy = msg.message(1, "pre-2.4 operation")?;
        let (number, operation) = match (current, legacy) {
            (Some(current), None) => current,
            (None, Some(legacy)) => {
                let (number, operation) = legacy
                    .oneof(1..=39, "pre-2.4 operation")?
                    .ok_or_else(|| legacy.error("pre-2.4 operation has no alternative"))?;
                let number = current_operation(number)
                    .ok_or_else(|| legacy.error(format!("unknown operation {number}")))?;
                (number, operation)
            }
            (Some(_), Some(_)) => {
                return Err(msg.error("expression carries both operation layouts"));
            }
            (None, None) => return Err(msg.error("expression has no operation")),
        };
        let mut kind = self.operation(number, &operation)?;
        if let KlibIrExprKind::FunctionReference {
            access,
            reflection_target,
        } = &kind
        {
            let signatures = &mut self.file.signatures;
            if let Some(rich) = super::reference_upgrade::upgrade(
                &mut self.arena,
                ty,
                access,
                reflection_target.as_ref(),
                &mut || signatures.synthetic_local(),
            ) {
                kind = rich;
            }
        }
        Ok(self.push(ty, kind))
    }

    fn optional_expression(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<Option<KlibIrExprId>, KlibIrDecodeError> {
        msg.message(number, context)?
            .map(|expression| self.expression(&expression))
            .transpose()
    }

    fn required_expression(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<KlibIrExprId, KlibIrDecodeError> {
        let expression = msg.required(number, context)?;
        self.expression(&expression)
    }

    fn expressions(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
        context: &str,
    ) -> Result<Vec<KlibIrExprId>, KlibIrDecodeError> {
        msg.messages(number, context)?
            .iter()
            .map(|expression| self.expression(expression))
            .collect()
    }

    /// An argument slot: `IrMissingExpression` is an argument the call does not supply.
    fn argument(&mut self, msg: &Msg<'_>) -> Result<Option<KlibIrExprId>, KlibIrDecodeError> {
        let id = self.expression(msg)?;
        Ok(match self.arena.expr(id).kind {
            KlibIrExprKind::Missing => None,
            _ => Some(id),
        })
    }

    /// `NullableIrExpression`.
    fn nullable_argument(
        &mut self,
        msg: &Msg<'_>,
    ) -> Result<Option<KlibIrExprId>, KlibIrDecodeError> {
        msg.message(1, "nullable argument")?
            .map(|expression| self.argument(&expression))
            .transpose()
            .map(Option::flatten)
    }

    /// A member access in either layout. `legacy`, `arguments` and `type_arguments` are the field
    /// numbers this message kind gives its pre-2.4 member access, arguments and type arguments.
    fn access(
        &mut self,
        msg: &Msg<'_>,
        symbol: KlibIrSymbol,
        legacy: u64,
        arguments: u64,
        type_arguments: u64,
        origin: Option<u64>,
    ) -> Result<KlibIrMemberAccess, KlibIrDecodeError> {
        let current = msg.messages(arguments, "argument")?;
        let current_types = msg.packed(type_arguments, "type argument")?;
        let (arguments, types) = match msg.message(legacy, "pre-2.4 member access")? {
            None => {
                let mut values = Vec::with_capacity(current.len());
                for argument in &current {
                    values.push(self.argument(argument)?);
                }
                (KlibIrArguments::Flat(values), current_types)
            }
            Some(access) => {
                if !current.is_empty() || !current_types.is_empty() {
                    return Err(msg.error("member access carries both argument layouts"));
                }
                let flat = access.messages(6, "pre-2.4 argument")?;
                let regular = access.messages(3, "regular argument")?;
                let dispatch = access.message(1, "dispatch receiver")?;
                let extension = access.message(2, "extension receiver")?;
                let arguments = if flat.is_empty() {
                    let dispatch_receiver = dispatch.map(|d| self.expression(&d)).transpose()?;
                    let extension_receiver = extension.map(|e| self.expression(&e)).transpose()?;
                    let mut values = Vec::with_capacity(regular.len());
                    for argument in &regular {
                        values.push(self.nullable_argument(argument)?);
                    }
                    KlibIrArguments::Split {
                        dispatch_receiver,
                        extension_receiver,
                        values,
                    }
                } else {
                    if dispatch.is_some() || extension.is_some() || !regular.is_empty() {
                        return Err(access.error("pre-2.4 member access mixes argument layouts"));
                    }
                    let mut values = Vec::with_capacity(flat.len());
                    for argument in &flat {
                        values.push(self.nullable_argument(argument)?);
                    }
                    KlibIrArguments::Flat(values)
                };
                (arguments, access.packed(4, "type argument")?)
            }
        };
        let type_arguments = types
            .into_iter()
            .map(|raw| self.optional_type(Some(raw)))
            .collect::<Result<_, _>>()?;
        let origin = match origin {
            Some(number) => self.optional_string(msg, number, "origin")?,
            None => None,
        };
        Ok(KlibIrMemberAccess {
            symbol,
            arguments,
            type_arguments,
            origin,
        })
    }

    fn loop_(&mut self, msg: &Msg<'_>) -> Result<KlibIrLoop, KlibIrDecodeError> {
        let found = msg.required(1, "loop")?;
        let id = int32(found.required_varint(1, "loop id")?);
        Ok(KlibIrLoop {
            id: u32::try_from(id).map_err(|_| found.error(format!("negative loop id {id}")))?,
            condition: self.required_expression(&found, 2, "loop condition")?,
            label: self.optional_string(&found, 3, "loop label")?,
            body: self.optional_expression(&found, 4, "loop body")?,
            origin: self.optional_string(&found, 5, "loop origin")?,
        })
    }

    fn jump(&self, msg: &Msg<'_>) -> Result<(u32, Option<String>), KlibIrDecodeError> {
        let id = int32(msg.required_varint(1, "loop id")?);
        let id = u32::try_from(id).map_err(|_| msg.error(format!("negative loop id {id}")))?;
        Ok((id, self.optional_string(msg, 2, "loop label")?))
    }

    fn block(
        &mut self,
        msg: &Msg<'_>,
    ) -> Result<(Vec<KlibIrStatement>, Option<String>), KlibIrDecodeError> {
        Ok((
            self.statements(msg, 1)?,
            self.optional_string(msg, 2, "block origin")?,
        ))
    }

    fn operation(
        &mut self,
        number: u64,
        op: &Msg<'_>,
    ) -> Result<KlibIrExprKind, KlibIrDecodeError> {
        use KlibIrExprKind as K;
        Ok(match number {
            5 => K::Const(
                decode_literal(self.file.strings, op.fields.clone())?
                    .ok_or_else(|| op.error("constant has no literal"))?,
            ),
            6 => K::GetValue {
                symbol: self.required_symbol(op, 1, "read value")?,
                origin: self.optional_string(op, 2, "origin")?,
            },
            7 => K::SetValue {
                symbol: self.required_symbol(op, 1, "written value")?,
                value: self.required_expression(op, 2, "written value")?,
                origin: self.optional_string(op, 3, "origin")?,
            },
            8 => {
                let symbol = self.required_symbol(op, 1, "callee")?;
                K::Call {
                    access: self.access(op, symbol, 2, 5, 6, Some(4))?,
                    super_qualifier: self.optional_symbol(op, 3, "super qualifier")?,
                }
            }
            9 => {
                let symbol = self.required_symbol(op, 1, "constructor")?;
                let count = op.required_varint(2, "constructor type argument count")?;
                K::ConstructorCall {
                    access: self.access(op, symbol, 3, 5, 6, Some(4))?,
                    constructor_type_arguments: u32::try_from(int32(count))
                        .map_err(|_| op.error("negative constructor type argument count"))?,
                }
            }
            10 => {
                let (statements, origin) = self.block(op)?;
                K::Block { statements, origin }
            }
            11 => {
                let symbol = self.required_symbol(op, 1, "returnable block")?;
                let (statements, origin) = self.block(&op.required(2, "returnable block base")?)?;
                K::ReturnableBlock {
                    symbol,
                    statements,
                    origin,
                }
            }
            12 => K::Return {
                target: self.required_symbol(op, 1, "return target")?,
                value: self.required_expression(op, 2, "returned value")?,
            },
            13 => {
                let mut branches = Vec::new();
                for statement in op.messages(1, "when branch")? {
                    let branch = statement.required(5, "when branch")?;
                    branches.push(KlibIrBranch {
                        condition: self.required_expression(&branch, 1, "branch condition")?,
                        result: self.required_expression(&branch, 2, "branch result")?,
                    });
                }
                K::When {
                    branches,
                    origin: self.optional_string(op, 2, "origin")?,
                }
            }
            14 => K::TypeOperator {
                operator: match op.required_varint(1, "type operator")? {
                    1 => KlibIrTypeOperator::Cast,
                    2 => KlibIrTypeOperator::ImplicitCast,
                    3 => KlibIrTypeOperator::ImplicitNotNull,
                    4 => KlibIrTypeOperator::ImplicitCoercionToUnit,
                    5 => KlibIrTypeOperator::ImplicitIntegerCoercion,
                    6 => KlibIrTypeOperator::SafeCast,
                    7 => KlibIrTypeOperator::InstanceOf,
                    8 => KlibIrTypeOperator::NotInstanceOf,
                    9 => KlibIrTypeOperator::SamConversion,
                    10 => KlibIrTypeOperator::ImplicitDynamicCast,
                    11 => KlibIrTypeOperator::ReinterpretCast,
                    other => return Err(op.error(format!("unknown type operator {other}"))),
                },
                operand: self.ty(op.required_varint(2, "type operand")?)?,
                argument: self.required_expression(op, 3, "type operator argument")?,
            },
            15 => {
                let access = op.required(1, "field access")?;
                K::GetField {
                    symbol: self.required_symbol(&access, 1, "field")?,
                    super_qualifier: self.optional_symbol(&access, 2, "super qualifier")?,
                    receiver: self.optional_expression(&access, 3, "field receiver")?,
                    origin: self.optional_string(op, 2, "origin")?,
                }
            }
            16 => {
                let access = op.required(1, "field access")?;
                K::SetField {
                    symbol: self.required_symbol(&access, 1, "field")?,
                    super_qualifier: self.optional_symbol(&access, 2, "super qualifier")?,
                    receiver: self.optional_expression(&access, 3, "field receiver")?,
                    value: self.required_expression(op, 2, "field value")?,
                    origin: self.optional_string(op, 3, "origin")?,
                }
            }
            17 => K::GetObject(self.required_symbol(op, 1, "object")?),
            18 => K::GetClass(self.required_expression(op, 1, "class of")?),
            19 => K::ClassReference {
                class: self.required_symbol(op, 1, "referenced class")?,
                class_type: self.ty(op.required_varint(2, "class reference type")?)?,
            },
            20 => K::GetEnumValue(self.required_symbol(op, 1, "enum entry")?),
            21 => {
                let (statements, origin) = self.block(op)?;
                K::Composite { statements, origin }
            }
            22 => {
                let (loop_id, label) = self.jump(op)?;
                K::Break { loop_id, label }
            }
            23 => {
                let (loop_id, label) = self.jump(op)?;
                K::Continue { loop_id, label }
            }
            24 => K::While(self.loop_(op)?),
            25 => K::DoWhile(self.loop_(op)?),
            26 | 27 => {
                let symbol = self.required_symbol(op, 1, "constructor")?;
                let access = self.access(op, symbol, 2, 3, 4, None)?;
                if number == 26 {
                    K::DelegatingConstructorCall(access)
                } else {
                    K::EnumConstructorCall(access)
                }
            }
            28 => K::InstanceInitializerCall(self.required_symbol(op, 1, "initialized class")?),
            29 => K::StringConcat(self.expressions(op, 1, "concatenated value")?),
            30 => K::Throw(self.required_expression(op, 1, "thrown value")?),
            31 => {
                let result = self.required_expression(op, 1, "try result")?;
                let mut catches = Vec::new();
                for statement in op.messages(2, "catch")? {
                    let catch = statement.required(6, "catch")?;
                    let parameter = self.variable(&catch.required(1, "catch parameter")?)?;
                    catches.push(KlibIrCatch {
                        parameter,
                        result: self.required_expression(&catch, 2, "catch result")?,
                    });
                }
                K::Try {
                    result,
                    catches,
                    finally: self.optional_expression(op, 3, "finally")?,
                }
            }
            32 => {
                let element_type = self.ty(op.required_varint(1, "vararg element type")?)?;
                let mut elements = Vec::new();
                for element in op.messages(2, "vararg element")? {
                    let (kind, value) = element
                        .oneof(1..=2, "vararg element")?
                        .ok_or_else(|| element.error("vararg element is empty"))?;
                    elements.push(if kind == 1 {
                        KlibIrVarargElement::Expression(self.expression(&value)?)
                    } else {
                        KlibIrVarargElement::Spread(self.required_expression(&value, 1, "spread")?)
                    });
                }
                K::Vararg {
                    element_type,
                    elements,
                }
            }
            33 => K::DynamicMember {
                member: self.string(op.required_varint(1, "dynamic member")?, "dynamic member")?,
                receiver: self.required_expression(op, 2, "dynamic receiver")?,
            },
            34 => K::DynamicOperator {
                operator: u32::try_from(op.required_varint(1, "dynamic operator")?)
                    .map_err(|_| op.error("dynamic operator exceeds u32"))?,
                receiver: self.required_expression(op, 2, "dynamic receiver")?,
                arguments: self.expressions(op, 3, "dynamic argument")?,
            },
            35 => K::LocalDelegatedPropertyReference {
                delegate: self.optional_symbol(op, 1, "delegate")?,
                getter: self.optional_symbol(op, 2, "getter")?,
                setter: self.optional_symbol(op, 3, "setter")?,
                symbol: self.required_symbol(op, 4, "local delegated property")?,
                origin: self.optional_string(op, 5, "origin")?,
            },
            36 => K::FunctionExpression {
                function: self.function(&op.required(1, "function expression")?, false)?,
                origin: self.optional_string(op, 2, "origin")?,
            },
            37 => K::Error {
                description: self.string(op.required_varint(1, "error")?, "error description")?,
            },
            38 => K::ErrorCall {
                description: self.string(op.required_varint(1, "error")?, "error description")?,
                receiver: self.optional_expression(op, 2, "error receiver")?,
                arguments: self.expressions(op, 3, "error argument")?,
            },
            39 => {
                let symbol = self.required_symbol(op, 1, "referenced function")?;
                K::FunctionReference {
                    access: self.access(op, symbol, 3, 5, 6, Some(2))?,
                    reflection_target: self.optional_symbol(op, 4, "reflection target")?,
                }
            }
            40 => {
                let symbol = self.required_symbol(op, 6, "referenced property")?;
                K::PropertyReference {
                    access: self.access(op, symbol, 5, 7, 8, Some(4))?,
                    field: self.optional_symbol(op, 1, "field")?,
                    getter: self.optional_symbol(op, 2, "getter")?,
                    setter: self.optional_symbol(op, 3, "setter")?,
                }
            }
            41 => K::RichFunctionReference {
                bound_values: self.expressions(op, 1, "bound value")?,
                reflection_target: self.optional_symbol(op, 2, "reflection target")?,
                overridden: self.required_symbol(op, 3, "overridden function")?,
                invoke: self.function(&op.required(4, "invoke function")?, false)?,
                flags: op.varint(5, "flags")?.unwrap_or(0),
                origin: self.optional_string(op, 6, "origin")?,
            },
            42 => K::RichPropertyReference {
                bound_values: self.expressions(op, 1, "bound value")?,
                reflection_target: self.optional_symbol(op, 2, "reflection target")?,
                getter: self.function(&op.required(3, "getter function")?, false)?,
                setter: op
                    .message(4, "setter function")?
                    .map(|setter| self.function(&setter, false))
                    .transpose()?,
                origin: self.optional_string(op, 5, "origin")?,
            },
            43 => {
                let inlined_function = self.optional_symbol(op, 1, "inlined function")?;
                let file = self
                    .file_reference(op, 2, 6)?
                    .ok_or_else(|| op.error("inlined block names no file"))?;
                let start_offset = int32(op.required_varint(4, "inlined start offset")?);
                let end_offset = int32(op.required_varint(5, "inlined end offset")?);
                let (statements, origin) = self.block(&op.required(3, "inlined block base")?)?;
                K::InlinedFunctionBlock {
                    inlined_function,
                    file,
                    start_offset,
                    end_offset,
                    statements,
                    origin,
                }
            }
            44 => K::Missing,
            other => return Err(op.error(format!("unknown operation {other}"))),
        })
    }

    // ---- statements -------------------------------------------------------------------------

    fn statements(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
    ) -> Result<Vec<KlibIrStatement>, KlibIrDecodeError> {
        msg.messages(number, "statement")?
            .iter()
            .map(|statement| self.statement(statement))
            .collect()
    }

    fn statement(&mut self, msg: &Msg<'_>) -> Result<KlibIrStatement, KlibIrDecodeError> {
        let (kind, value) = msg
            .oneof(2..=7, "IrStatement")?
            .ok_or_else(|| msg.error("statement is empty"))?;
        match kind {
            2 => {
                let (kind, declaration) = value
                    .oneof(1..=12, "IrDeclaration")?
                    .ok_or_else(|| value.error("declaration is empty"))?;
                Ok(match kind {
                    2 => KlibIrStatement::Class(self.class(&declaration)?),
                    6 => KlibIrStatement::Function(self.function(&declaration, false)?),
                    9 => KlibIrStatement::Variable(self.variable(&declaration)?),
                    11 => KlibIrStatement::LocalDelegatedProperty(
                        self.local_delegated_property(&declaration)?,
                    ),
                    12 => KlibIrStatement::TypeAlias(self.type_alias(&declaration)?),
                    other => {
                        return Err(declaration
                            .error(format!("declaration kind {other} cannot be a statement")))
                    }
                })
            }
            3 => Ok(KlibIrStatement::Expression(self.expression(&value)?)),
            other => Err(value.error(format!("statement kind {other} outside its owner"))),
        }
    }

    // ---- declarations -----------------------------------------------------------------------

    /// `IrAnnotation`: a constructor call of the annotation class.
    fn annotation(&mut self, msg: &Msg<'_>) -> Result<KlibIrAnnotation, KlibIrDecodeError> {
        let symbol = self.required_symbol(msg, 1, "annotation constructor")?;
        let count = msg.required_varint(2, "annotation type argument count")?;
        Ok(KlibIrAnnotation {
            access: self.access(msg, symbol, 3, 5, 6, Some(4))?,
            constructor_type_arguments: u32::try_from(int32(count))
                .map_err(|_| msg.error("negative annotation type argument count"))?,
        })
    }

    fn annotations(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
    ) -> Result<Vec<KlibIrAnnotation>, KlibIrDecodeError> {
        msg.messages(number, "annotation")?
            .iter()
            .map(|annotation| self.annotation(annotation))
            .collect()
    }

    /// The `IrDeclarationBase` a declaration message carries as its field 1.
    fn base(&mut self, declaration: &Msg<'_>) -> Result<KlibIrDeclarationBase, KlibIrDecodeError> {
        let base = declaration.required(1, "declaration base")?;
        let symbol = self.required_symbol(&base, 1, "declaration symbol")?;
        let origin = self.string(base.required_varint(2, "declaration origin")?, "origin")?;
        let flags = base.varint(4, "declaration flags")?.unwrap_or(0);
        let annotations = self.annotations(&base, 5)?;
        Ok(KlibIrDeclarationBase {
            symbol,
            origin,
            flags,
            annotations,
        })
    }

    fn name_and_type(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
    ) -> Result<(String, KlibIrTypeId), KlibIrDecodeError> {
        let (name, ty) = lattice(msg.required_varint(number, "name and type")?);
        Ok((self.string(name, "name")?, self.ty(ty)?))
    }

    fn file_entry(&self, msg: &Msg<'_>) -> Result<KlibIrFileEntry, KlibIrDecodeError> {
        let name = match self.optional_string(msg, 4, "file entry name")? {
            Some(name) => name,
            None => {
                let name = unique_bytes(&msg.fields, 1, "file entry name", msg.entry)?
                    .ok_or_else(|| msg.error("file entry has no name"))?;
                std::str::from_utf8(name.value)
                    .map_err(|_| msg.error("file entry name is not UTF-8"))?
                    .to_owned()
            }
        };
        let relative = msg.packed(5, "line start offset delta")?;
        let line_start_offsets = if relative.is_empty() {
            msg.packed(2, "line start offset")?
                .into_iter()
                .map(int32)
                .collect()
        } else {
            let mut offsets = Vec::with_capacity(relative.len());
            let mut offset = 0i32;
            for delta in relative {
                offset = offset
                    .checked_add(int32(delta))
                    .ok_or_else(|| msg.error("file entry line start offset overflows i32"))?;
                offsets.push(offset);
            }
            offsets
        };
        let first_relevant_line_index =
            int32(msg.varint(3, "first relevant line index")?.unwrap_or(0));
        Ok(KlibIrFileEntry {
            name,
            line_start_offsets,
            first_relevant_line_index,
        })
    }

    /// A file entry given either by its table id (`id_number`) or in place (`entry_number`).
    fn file_reference(
        &mut self,
        msg: &Msg<'_>,
        entry_number: u64,
        id_number: u64,
    ) -> Result<Option<Arc<KlibIrFileEntry>>, KlibIrDecodeError> {
        match (
            msg.message(entry_number, "file entry")?,
            msg.varint(id_number, "file entry id")?,
        ) {
            (None, None) => Ok(None),
            (Some(entry), None) => self.file_entry(&entry).map(Arc::new).map(Some),
            (None, Some(id)) => self.indexed_file_entry(msg, id).map(Some),
            (Some(_), Some(_)) => Err(msg.error("file given both in place and by id")),
        }
    }

    fn indexed_file_entry(
        &mut self,
        msg: &Msg<'_>,
        id: u64,
    ) -> Result<Arc<KlibIrFileEntry>, KlibIrDecodeError> {
        let id = u32::try_from(id).map_err(|_| msg.error("file entry id exceeds u32"))?;
        if let Some(entry) = self.file.file_entries.decoded.get(&id) {
            return Ok(Arc::clone(entry));
        }
        let encoded = self.file.file_entries.encoded.as_ref().ok_or_else(|| {
            msg.error(format!(
                "file entry {id} is absent because this component has no {FILE_ENTRIES}"
            ))
        })?;
        let bytes = encoded
            .get(id as usize)
            .ok_or_else(|| msg.error(format!("file entry {id} is absent from {FILE_ENTRIES}")))?;
        let entry = Arc::new(self.file_entry(&Msg::parse(bytes, 0, FILE_ENTRIES)?)?);
        self.file
            .file_entries
            .decoded
            .insert(id, Arc::clone(&entry));
        Ok(entry)
    }

    fn parameter(&mut self, msg: &Msg<'_>) -> Result<KlibIrParameter, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let (name, ty) = self.name_and_type(msg, 2)?;
        let vararg_element_type = msg
            .varint(3, "vararg element type")?
            .map(|raw| self.ty(raw))
            .transpose()?;
        let default_value = msg
            .varint(4, "default value")?
            .map(|raw| self.expression_entry(raw, "default value"))
            .transpose()?;
        Ok(KlibIrParameter {
            base,
            name,
            ty,
            vararg_element_type,
            default_value,
        })
    }

    fn type_parameters(
        &mut self,
        msg: &Msg<'_>,
        number: u64,
    ) -> Result<Vec<KlibIrTypeParameter>, KlibIrDecodeError> {
        let mut parameters = Vec::new();
        for parameter in msg.messages(number, "type parameter")? {
            let base = self.base(&parameter)?;
            let name = self.string(parameter.required_varint(2, "type parameter name")?, "name")?;
            let supertypes = parameter
                .packed(3, "type parameter bound")?
                .into_iter()
                .map(|raw| self.ty(raw))
                .collect::<Result<_, _>>()?;
            parameters.push(KlibIrTypeParameter {
                base,
                name,
                supertypes,
            });
        }
        Ok(parameters)
    }

    /// `IrFunction` (or `IrConstructor` when `constructor`): both wrap an `IrFunctionBase`.
    fn function(
        &mut self,
        msg: &Msg<'_>,
        constructor: bool,
    ) -> Result<KlibIrFunctionId, KlibIrDecodeError> {
        self.nested(msg, |decoder| decoder.nested_function(msg, constructor))
    }

    fn nested_function(
        &mut self,
        msg: &Msg<'_>,
        constructor: bool,
    ) -> Result<KlibIrFunctionId, KlibIrDecodeError> {
        let function = msg.required(1, "function base")?;
        let base = self.base(&function)?;
        let (name, return_type) = self.name_and_type(&function, 2)?;
        let type_parameters = self.type_parameters(&function, 3)?;
        let dispatch_receiver = function
            .message(4, "dispatch receiver")?
            .map(|p| self.parameter(&p))
            .transpose()?;
        let context_parameters = function
            .messages(9, "context parameter")?
            .iter()
            .map(|p| self.parameter(p))
            .collect::<Result<_, _>>()?;
        let extension_receiver = function
            .message(5, "extension receiver")?
            .map(|p| self.parameter(&p))
            .transpose()?;
        let regular_parameters = function
            .messages(6, "regular parameter")?
            .iter()
            .map(|p| self.parameter(p))
            .collect::<Result<_, _>>()?;
        let body = function
            .varint(7, "function body")?
            .map(|raw| self.statement_body_entry(raw, "function body"))
            .transpose()?;
        let companion_extension_class =
            self.optional_symbol(&function, 10, "companion extension class")?;
        let (overridden, prepared_inline_file) = if constructor {
            (Vec::new(), None)
        } else {
            let overridden = msg
                .packed(2, "overridden function")?
                .into_iter()
                .map(|code| self.symbol(code))
                .collect::<Result<_, _>>()?;
            let file = msg
                .varint(3, "prepared inline file entry")?
                .map(|id| self.indexed_file_entry(msg, id))
                .transpose()?;
            (overridden, file)
        };
        let id =
            KlibIrFunctionId(u32::try_from(self.arena.functions.len()).expect("arena fits u32"));
        self.arena.functions.push(KlibIrFunction {
            base,
            name,
            constructor,
            type_parameters,
            dispatch_receiver,
            context_parameters,
            extension_receiver,
            regular_parameters,
            return_type,
            overridden,
            companion_extension_class,
            prepared_inline_file,
            body,
        });
        Ok(id)
    }

    fn variable(&mut self, msg: &Msg<'_>) -> Result<KlibIrVariableId, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let (name, ty) = self.name_and_type(msg, 2)?;
        let initializer = self.optional_expression(msg, 3, "variable initializer")?;
        let id =
            KlibIrVariableId(u32::try_from(self.arena.variables.len()).expect("arena fits u32"));
        self.arena.variables.push(KlibIrVariable {
            base,
            name,
            ty,
            initializer,
        });
        Ok(id)
    }

    fn field(&mut self, msg: &Msg<'_>) -> Result<KlibIrField, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let (name, ty) = self.name_and_type(msg, 2)?;
        let initializer = msg
            .varint(3, "field initializer")?
            .map(|raw| self.expression_entry(raw, "field initializer"))
            .transpose()?;
        Ok(KlibIrField {
            base,
            name,
            ty,
            initializer,
        })
    }

    fn property(&mut self, msg: &Msg<'_>) -> Result<KlibIrProperty, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let name = self.string(msg.required_varint(2, "property name")?, "name")?;
        let backing_field = msg
            .message(3, "backing field")?
            .map(|field| self.field(&field))
            .transpose()?;
        let getter = msg
            .message(4, "getter")?
            .map(|getter| self.function(&getter, false))
            .transpose()?;
        let setter = msg
            .message(5, "setter")?
            .map(|setter| self.function(&setter, false))
            .transpose()?;
        Ok(KlibIrProperty {
            base,
            name,
            backing_field,
            getter,
            setter,
        })
    }

    fn local_delegated_property(
        &mut self,
        msg: &Msg<'_>,
    ) -> Result<KlibIrLocalDelegatedProperty, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let (name, ty) = self.name_and_type(msg, 2)?;
        Ok(KlibIrLocalDelegatedProperty {
            base,
            name,
            ty,
            delegate: msg
                .message(3, "delegate")?
                .map(|delegate| self.variable(&delegate))
                .transpose()?,
            getter: msg
                .message(4, "getter")?
                .map(|getter| self.function(&getter, false))
                .transpose()?,
            setter: msg
                .message(5, "setter")?
                .map(|setter| self.function(&setter, false))
                .transpose()?,
        })
    }

    fn type_alias(&mut self, msg: &Msg<'_>) -> Result<KlibIrTypeAlias, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let (name, expanded) = self.name_and_type(msg, 2)?;
        Ok(KlibIrTypeAlias {
            base,
            name,
            expanded,
            type_parameters: self.type_parameters(msg, 3)?,
        })
    }

    fn class(&mut self, msg: &Msg<'_>) -> Result<KlibIrClassId, KlibIrDecodeError> {
        self.nested(msg, |decoder| decoder.nested_class(msg))
    }

    fn nested_class(&mut self, msg: &Msg<'_>) -> Result<KlibIrClassId, KlibIrDecodeError> {
        let base = self.base(msg)?;
        let name = self.string(msg.required_varint(2, "class name")?, "name")?;
        let this_receiver = msg
            .message(3, "this receiver")?
            .map(|p| self.parameter(&p))
            .transpose()?;
        let type_parameters = self.type_parameters(msg, 4)?;
        let mut members = Vec::new();
        for member in msg.messages(5, "class member")? {
            members.push(self.member(&member)?);
        }
        let supertypes = msg
            .packed(6, "supertype")?
            .into_iter()
            .map(|raw| self.ty(raw))
            .collect::<Result<_, _>>()?;
        let value_class_representation = self.value_class_representation(msg)?;
        let sealed_subclasses = msg
            .packed(8, "sealed subclass")?
            .into_iter()
            .map(|code| self.symbol(code))
            .collect::<Result<_, _>>()?;
        let id = KlibIrClassId(u32::try_from(self.arena.classes.len()).expect("arena fits u32"));
        self.arena.classes.push(KlibIrClass {
            base,
            name,
            this_receiver,
            type_parameters,
            supertypes,
            members,
            value_class_representation,
            sealed_subclasses,
        });
        Ok(id)
    }

    /// `IrClass.inline_class_representation` (field 7) or, from Kotlin 2.4.0 and 2.4.10,
    /// `multi_field_value_class_representation` (field 9): at most one of them.
    fn value_class_representation(
        &mut self,
        class: &Msg<'_>,
    ) -> Result<Option<KlibIrValueClassRepresentation>, KlibIrDecodeError> {
        match (
            class.message(7, "inline class representation")?,
            class.message(9, "multi-field value class representation")?,
        ) {
            (None, None) => Ok(None),
            (Some(inline), None) => Ok(Some(KlibIrValueClassRepresentation::Inline {
                underlying_property: self.string(
                    inline.required_varint(1, "underlying property")?,
                    "underlying property",
                )?,
                underlying_type: self.ty(inline.required_varint(2, "underlying type")?)?,
            })),
            (None, Some(multi)) => {
                let names = multi.packed(1, "underlying property name")?;
                let types = multi.packed(2, "underlying property type")?;
                if names.len() != types.len() {
                    return Err(multi.error(format!(
                        "multi-field value class has {} property names and {} types",
                        names.len(),
                        types.len()
                    )));
                }
                let underlying_properties = names
                    .into_iter()
                    .zip(types)
                    .map(|(name, ty)| Ok((self.string(name, "underlying property")?, self.ty(ty)?)))
                    .collect::<Result<_, KlibIrDecodeError>>()?;
                Ok(Some(KlibIrValueClassRepresentation::MultiField {
                    underlying_properties,
                }))
            }
            (Some(_), Some(_)) => {
                Err(class.error("class is both a single-field and a multi-field value class"))
            }
        }
    }

    /// One `IrDeclaration` that may stand at file or class level.
    fn member(&mut self, msg: &Msg<'_>) -> Result<KlibIrMember, KlibIrDecodeError> {
        let (kind, declaration) = msg
            .oneof(1..=12, "IrDeclaration")?
            .ok_or_else(|| msg.error("declaration is empty"))?;
        Ok(match kind {
            1 => {
                let base = self.base(&declaration)?;
                let body = self.statement_body_entry(
                    declaration.required_varint(2, "anonymous initializer body")?,
                    "anonymous initializer body",
                )?;
                let KlibIrBody::Block(statements) = body else {
                    return Err(declaration.error("anonymous initializer has a synthetic body"));
                };
                KlibIrMember::AnonymousInitializer { base, statements }
            }
            2 => KlibIrMember::Class(self.class(&declaration)?),
            3 => KlibIrMember::Function(self.function(&declaration, true)?),
            4 => {
                let base = self.base(&declaration)?;
                let name = self.string(declaration.required_varint(2, "entry name")?, "name")?;
                let initializer = declaration
                    .varint(3, "enum entry initializer")?
                    .map(|raw| self.expression_entry(raw, "enum entry initializer"))
                    .transpose()?;
                let class = declaration
                    .message(4, "enum entry class")?
                    .map(|class| self.class(&class))
                    .transpose()?;
                KlibIrMember::EnumEntry(KlibIrEnumEntry {
                    base,
                    name,
                    initializer,
                    class,
                })
            }
            5 => KlibIrMember::Field(self.field(&declaration)?),
            6 => KlibIrMember::Function(self.function(&declaration, false)?),
            7 => KlibIrMember::Property(self.property(&declaration)?),
            12 => KlibIrMember::TypeAlias(self.type_alias(&declaration)?),
            other => {
                return Err(declaration.error(format!(
                    "declaration kind {other} cannot be a file or class member"
                )))
            }
        })
    }
}

/// Whether `class` is `outer` or a class nested in it through class members, pushing onto
/// `enclosing` the names of the classes that contain it, outermost first.
fn nested_class_path<'a>(
    arena: &'a KlibIrArena,
    outer: KlibIrClassId,
    class: KlibIrClassId,
    enclosing: &mut Vec<&'a str>,
) -> bool {
    if outer == class {
        return true;
    }
    let declaration = arena.class(outer);
    enclosing.push(declaration.name.as_str());
    for member in &declaration.members {
        if let KlibIrMember::Class(nested) = member {
            if nested_class_path(arena, *nested, class, enclosing) {
                return true;
            }
        }
    }
    enclosing.pop();
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(mut value: u64, into: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            into.push(byte | if value == 0 { 0 } else { 0x80 });
            if value == 0 {
                return;
            }
        }
    }

    fn varint_field(number: u64, value: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_varint(number << 3, &mut bytes);
        push_varint(value, &mut bytes);
        bytes
    }

    fn bytes_field(number: u64, value: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_varint((number << 3) | 2, &mut bytes);
        push_varint(value.len() as u64, &mut bytes);
        bytes.extend_from_slice(value);
        bytes
    }

    /// `IdSignature.public_sig` for `package.declaration`, by string-table index.
    fn public_signature(package: u64, declaration: u64) -> Vec<u8> {
        let mut common = bytes_field(1, &{
            let mut path = Vec::new();
            push_varint(package, &mut path);
            path
        });
        common.extend(bytes_field(2, &{
            let mut path = Vec::new();
            push_varint(declaration, &mut path);
            path
        }));
        bytes_field(1, &common)
    }

    /// `IdSignature.scoped_local_sig`: identity private to the file.
    fn local_signature(slot: u64) -> Vec<u8> {
        varint_field(4, slot)
    }

    const FUNCTION: u64 = 0;
    const VALUE_PARAMETER: u64 = 4;

    fn symbol(slot: u64, kind: u64) -> u64 {
        (slot << 8) | kind
    }

    fn get_value(slot: u64) -> Vec<u8> {
        bytes_field(6, &varint_field(1, symbol(slot, VALUE_PARAMETER)))
    }

    fn missing() -> Vec<u8> {
        bytes_field(44, &[])
    }

    fn strings() -> Vec<String> {
        ["kotlin", "plus", "x"].map(str::to_string).to_vec()
    }

    fn decode(expression: &[u8]) -> (KlibIrArena, KlibIrExprId) {
        let strings = strings();
        let signatures = [public_signature(0, 1), local_signature(7)];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(3, &signatures, &strings),
            types: Vec::new(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        let mut decoder = TreeDecoder::new(&mut file);
        let id = decoder
            .expression(&Msg::parse(expression, 0, BODIES).unwrap())
            .unwrap();
        (decoder.into_arena(), id)
    }

    fn plus() -> KlibIrSymbol {
        let strings = strings();
        let signature = public_signature(0, 1);
        let signatures = [signature.as_slice()];
        SignatureTable::new(0, &signatures, &strings)
            .symbol(symbol(0, FUNCTION))
            .unwrap()
    }

    /// A decoded tree stays resident while its archive is shared, so it keeps no spare capacity
    /// from growing its arena one node at a time.
    #[test]
    fn a_finished_arena_keeps_no_spare_capacity() {
        let mut call = varint_field(1, symbol(0, FUNCTION));
        call.extend(bytes_field(5, &get_value(1)));
        call.extend(bytes_field(5, &get_value(1)));
        let (arena, _) = decode(&bytes_field(8, &call));
        assert_eq!(
            (arena.exprs.len(), arena.exprs.capacity()),
            (3, 3),
            "a call and its two reads, with no slack"
        );
        assert_eq!(arena.types.capacity(), arena.types.len());
        assert_eq!(arena.functions.capacity(), arena.functions.len());
        assert_eq!(arena.classes.capacity(), arena.classes.len());
        assert_eq!(arena.variables.capacity(), arena.variables.len());
        assert_eq!(arena.abbreviations.capacity(), arena.abbreviations.len());
    }

    #[test]
    fn a_missing_argument_is_an_unsupplied_slot() {
        let mut call = varint_field(1, symbol(0, FUNCTION));
        call.extend(bytes_field(5, &get_value(1)));
        call.extend(bytes_field(5, &missing()));
        let (arena, id) = decode(&bytes_field(8, &call));
        let KlibIrExprKind::Call {
            access,
            super_qualifier,
        } = &arena.expr(id).kind
        else {
            panic!("{:?}", arena.expr(id));
        };
        assert_eq!(super_qualifier, &None);
        assert_eq!(access.symbol, plus());
        let KlibIrArguments::Flat(arguments) = &access.arguments else {
            panic!("{:?}", access.arguments);
        };
        let [Some(read), None] = arguments.as_slice() else {
            panic!("{arguments:?}");
        };
        assert_eq!(
            arena.expr(*read).kind,
            KlibIrExprKind::GetValue {
                symbol: KlibIrSymbol {
                    kind: super::super::KlibIrSymbolKind::ValueParameter,
                    signature: KlibIrSignature::FileLocal { file: 3, slot: 1 },
                },
                origin: None,
            }
        );
    }

    #[test]
    fn a_pre_2_4_call_keeps_its_receivers_apart() {
        let mut access = bytes_field(1, &get_value(1));
        access.extend(bytes_field(3, &bytes_field(1, &get_value(1))));
        access.extend(bytes_field(3, &[]));
        let mut call = varint_field(1, symbol(0, FUNCTION));
        call.extend(bytes_field(2, &access));
        // IrOperationPre_2_4_0.call is alternative 3.
        let expression = bytes_field(1, &bytes_field(3, &call));
        let (arena, id) = decode(&expression);
        let KlibIrExprKind::Call { access, .. } = &arena.expr(id).kind else {
            panic!("{:?}", arena.expr(id));
        };
        let KlibIrArguments::Split {
            dispatch_receiver: Some(_),
            extension_receiver: None,
            values,
        } = &access.arguments
        else {
            panic!("{:?}", access.arguments);
        };
        assert!(matches!(values.as_slice(), [Some(_), None]), "{values:?}");
    }

    #[test]
    fn both_operation_layouts_in_one_expression_are_rejected() {
        let mut expression = bytes_field(1, &bytes_field(16, &varint_field(1, symbol(1, 4))));
        expression.extend(get_value(1));
        let strings = strings();
        let signatures = [public_signature(0, 1), local_signature(7)];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: Vec::new(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        let error = TreeDecoder::new(&mut file)
            .expression(&Msg::parse(&expression, 0, BODIES).unwrap())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid KLIB IR bodies.knb at byte 0: expression carries both operation layouts"
        );
    }

    #[test]
    fn every_pre_2_4_operation_maps_to_a_distinct_current_one() {
        let mapped = (1..=39)
            .map(|legacy| current_operation(legacy).unwrap())
            .collect::<crate::fx_hash::HashSet<_>>();
        assert_eq!(mapped.len(), 39);
        assert!(mapped.iter().all(|number| (5..=43).contains(number)));
        assert_eq!(current_operation(0), None);
        assert_eq!(current_operation(40), None);
    }

    /// A type table where type `i` is `type(i + 1) & Any` and the last type is a plain class.
    fn definitely_not_null_chain(length: usize) -> Vec<Vec<u8>> {
        let mut types = (1..length)
            .map(|next| {
                let mut packed = Vec::new();
                push_varint(next as u64, &mut packed);
                bytes_field(4, &bytes_field(1, &packed))
            })
            .collect::<Vec<_>>();
        types.push(bytes_field(5, &varint_field(2, symbol(0, 6))));
        types
    }

    #[test]
    fn an_over_deep_acyclic_type_chain_is_an_error_and_releases_its_depth() {
        let strings = strings();
        let signatures = [public_signature(0, 1)];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let deep = definitely_not_null_chain(MAX_DEPTH + 1);
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: deep.iter().map(Vec::as_slice).collect(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        let mut decoder = TreeDecoder::new(&mut file);
        let error = decoder.ty(0).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("invalid KLIB IR types.knt at byte 0: nesting exceeds {MAX_DEPTH} levels")
        );
        assert_eq!(decoder.depth, 0);
        assert!(decoder.types.is_empty(), "{:?}", decoder.types);
        // The deepest type that fits is still decoded after the failure, from the same decoder.
        let fitting = decoder.ty(1).unwrap();
        assert!(matches!(
            decoder.arena.ty(fitting),
            KlibIrType::DefinitelyNotNull(_)
        ));
        assert_eq!(decoder.depth, 0);
        assert_eq!(decoder.arena.types.len(), MAX_DEPTH);
    }

    #[test]
    fn tree_decoding_reaches_its_depth_limit_on_a_small_caller_stack() {
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(|| {
                let strings = strings();
                let signatures = [public_signature(0, 1)];
                let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
                let types = definitely_not_null_chain(MAX_DEPTH);
                let mut file = FileTables {
                    strings: &strings,
                    signatures: SignatureTable::new(0, &signatures, &strings),
                    types: types.iter().map(Vec::as_slice).collect(),
                    bodies: Vec::new(),
                    file_entries: FileEntryTable::default(),
                };
                let mut decoder = TreeDecoder::new(&mut file);
                decoder
                    .ty(0)
                    .expect("a type within the nesting limit decodes");
                assert_eq!(decoder.arena.types.len(), MAX_DEPTH);
            })
            .expect("start the small-stack decoder")
            .join()
            .expect("decode on an embedded caller stack");
    }

    /// `BinaryLattice.encode(even, odd)`.
    fn lattice_of(even: u64, odd: u64) -> u64 {
        (0..32).fold(0, |packed, bit| {
            packed | ((even >> bit) & 1) << (2 * bit) | ((odd >> bit) & 1) << (2 * bit + 1)
        })
    }

    const CLASS: u64 = 6;
    const TYPE_PARAMETER: u64 = 7;
    const TYPEALIAS: u64 = 14;

    fn declaration_strings() -> Vec<String> {
        ["kotlin", "Box", "DEFINED", "value", "Alias", "T", "Marker"]
            .map(str::to_string)
            .to_vec()
    }

    /// `IrDeclarationBase` with origin `DEFINED`, the given flags, and one `@Marker` annotation.
    fn declaration_base(symbol_code: u64, flags: u64) -> Vec<u8> {
        let mut base = varint_field(1, symbol_code);
        base.extend(varint_field(2, 2));
        base.extend(varint_field(4, flags));
        let mut annotation = varint_field(1, symbol(2, FUNCTION));
        annotation.extend(varint_field(2, 0));
        base.extend(bytes_field(5, &annotation));
        bytes_field(1, &base)
    }

    fn decode_member(declaration: &[u8]) -> (KlibIrArena, KlibIrMember) {
        let strings = declaration_strings();
        let signatures = [
            public_signature(0, 1),
            local_signature(9),
            public_signature(0, 6),
            public_signature(0, 4),
        ];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        // Type 0 is a class type over symbol slot 0; type 1 is the type parameter in slot 1.
        let types = [
            bytes_field(5, &varint_field(2, symbol(0, CLASS))),
            bytes_field(5, &varint_field(2, symbol(1, TYPE_PARAMETER))),
        ];
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: types.iter().map(Vec::as_slice).collect(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        let mut decoder = TreeDecoder::new(&mut file);
        let member = decoder
            .member(&Msg::parse(declaration, 0, DECLARATIONS).unwrap())
            .unwrap();
        (decoder.arena, member)
    }

    #[test]
    fn ir_file_field_7_must_name_an_existing_file_entry() {
        let strings = declaration_strings();
        let signatures: Vec<&[u8]> = Vec::new();
        let mut entry = varint_field(4, 1);
        entry.extend(varint_field(3, 5));
        entry.extend(bytes_field(5, &[12, 4, 9]));
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: Vec::new(),
            bodies: Vec::new(),
            file_entries: FileEntryTable {
                encoded: Some(vec![&entry]),
                ..FileEntryTable::default()
            },
        };
        let mut declaration_ids = Vec::new();
        push_varint(9, &mut declaration_ids);
        let mut valid = bytes_field(1, &declaration_ids);
        valid.extend(varint_field(7, 0));
        let header = ir_file_header(&mut file, &valid).unwrap();
        assert_eq!(header.declarations, [9]);
        assert!(header.package.is_empty());
        let source = header.source.unwrap();
        assert_eq!(source.name, strings[1]);
        assert_eq!(source.line_start_offsets, [12, 16, 25]);
        assert_eq!(source.first_relevant_line_index, 5);
        // `IrFile.fq_name` names the file's package by string-table indices.
        let mut package = Vec::new();
        push_varint(0, &mut package);
        push_varint(3, &mut package);
        let mut packaged = valid.clone();
        packaged.extend(bytes_field(3, &package));
        let header = ir_file_header(&mut file, &packaged).unwrap();
        assert_eq!(header.declarations, [9]);
        assert_eq!(header.package, ["kotlin", "value"]);
        assert!(Arc::ptr_eq(&source, &header.source.unwrap()));

        let mut absent = bytes_field(1, &declaration_ids);
        absent.extend(varint_field(7, 1));
        assert_eq!(
            ir_file_header(&mut file, &absent).unwrap_err().to_string(),
            "invalid KLIB IR files.knf at byte 0: file entry 1 is absent from fileEntries.knf"
        );
    }

    #[test]
    fn ir_file_field_3_spells_the_package_of_its_declarations() {
        let strings = declaration_strings();
        let signatures: Vec<&[u8]> = Vec::new();
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: Vec::new(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        let mut declaration_ids = Vec::new();
        push_varint(9, &mut declaration_ids);
        let mut package = Vec::new();
        push_varint(0, &mut package);
        push_varint(6, &mut package);
        let mut bytes = bytes_field(1, &declaration_ids);
        bytes.extend(bytes_field(3, &package));
        let mut entry = bytes_field(1, b"Legacy.kt");
        entry.extend(bytes_field(2, &[0, 4, 13]));
        bytes.extend(bytes_field(2, &entry));
        let header = ir_file_header(&mut file, &bytes).unwrap();
        assert_eq!(header.package, ["kotlin", "Marker"]);
        assert_eq!(header.declarations, [9]);
        let source = header.source.unwrap();
        assert_eq!(source.name, "Legacy.kt");
        assert_eq!(source.line_start_offsets, [0, 4, 13]);
        assert_eq!(source.first_relevant_line_index, 0);

        let mut absent = Vec::new();
        push_varint(7, &mut absent);
        let mut bytes = bytes_field(3, &absent);
        bytes.extend(bytes_field(2, &entry));
        assert!(ir_file_header(&mut file, &bytes).is_err());
    }

    #[test]
    fn a_prepared_inline_function_may_omit_its_optional_file_entry() {
        let strings = declaration_strings();
        let signatures = [
            public_signature(0, 1),
            local_signature(9),
            public_signature(0, 6),
        ];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let types = [bytes_field(5, &varint_field(2, symbol(0, CLASS)))];
        let entry = varint_field(4, 1);
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: types.iter().map(Vec::as_slice).collect(),
            bodies: Vec::new(),
            file_entries: FileEntryTable {
                encoded: Some(vec![&entry]),
                ..FileEntryTable::default()
            },
        };
        let mut function = declaration_base(symbol(0, FUNCTION), 0);
        function.extend(varint_field(2, lattice_of(1, 0)));
        let wrapper = bytes_field(1, &function);

        let mut decoder = TreeDecoder::new(&mut file);
        let id = decoder
            .function(&Msg::parse(&wrapper, 0, DECLARATIONS).unwrap(), false)
            .expect("the prepared function's file entry is optional");

        assert_eq!(decoder.arena.function(id).prepared_inline_file, None);
    }

    fn expected_base(slot: u64, kind: u64, flags: u64) -> KlibIrDeclarationBase {
        let strings = declaration_strings();
        let signatures = [
            public_signature(0, 1),
            local_signature(9),
            public_signature(0, 6),
            public_signature(0, 4),
        ];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let mut table = SignatureTable::new(0, &signatures, &strings);
        KlibIrDeclarationBase {
            symbol: table.symbol(symbol(slot, kind)).unwrap(),
            origin: "DEFINED".to_string(),
            flags,
            annotations: vec![KlibIrAnnotation {
                access: KlibIrMemberAccess {
                    symbol: table.symbol(symbol(2, FUNCTION)).unwrap(),
                    arguments: KlibIrArguments::Flat(Vec::new()),
                    type_arguments: Vec::new(),
                    origin: None,
                },
                constructor_type_arguments: 0,
            }],
        }
    }

    #[test]
    fn a_value_class_keeps_its_underlying_property_and_declaration_facts() {
        let mut class = declaration_base(symbol(0, CLASS), 0x2a);
        class.extend(varint_field(2, 1));
        let mut representation = varint_field(1, 3);
        representation.extend(varint_field(2, 0));
        class.extend(bytes_field(7, &representation));
        let (arena, member) = decode_member(&bytes_field(2, &class));
        let KlibIrMember::Class(id) = member else {
            panic!("{member:?}");
        };
        let class = arena.class(id);
        assert_eq!(class.base, expected_base(0, CLASS, 0x2a));
        assert_eq!(class.name, "Box");
        let Some(KlibIrValueClassRepresentation::Inline {
            underlying_property,
            underlying_type,
        }) = &class.value_class_representation
        else {
            panic!("{class:?}");
        };
        assert_eq!(underlying_property, "value");
        assert!(matches!(
            arena.ty(*underlying_type),
            KlibIrType::Simple { classifier, .. } if classifier == &expected_base(0, CLASS, 0).symbol
        ));
    }

    /// A class named `Box` carrying `IrMultiFieldValueClassRepresentation` with these names and
    /// types (string and type table indices).
    fn multi_field_class(names: &[u64], types: &[u64]) -> Vec<u8> {
        let packed = |values: &[u64]| {
            let mut bytes = Vec::new();
            for value in values {
                push_varint(*value, &mut bytes);
            }
            bytes
        };
        let mut class = declaration_base(symbol(0, CLASS), 0);
        class.extend(varint_field(2, 1));
        let mut representation = bytes_field(1, &packed(names));
        representation.extend(bytes_field(2, &packed(types)));
        class.extend(bytes_field(9, &representation));
        bytes_field(2, &class)
    }

    #[test]
    fn a_multi_field_value_class_keeps_each_underlying_property_in_order() {
        let (arena, member) = decode_member(&multi_field_class(&[3, 5], &[0, 1]));
        let KlibIrMember::Class(id) = member else {
            panic!("{member:?}");
        };
        let Some(KlibIrValueClassRepresentation::MultiField {
            underlying_properties,
        }) = &arena.class(id).value_class_representation
        else {
            panic!("{:?}", arena.class(id));
        };
        let classifiers = underlying_properties
            .iter()
            .map(|(name, ty)| match arena.ty(*ty) {
                KlibIrType::Simple { classifier, .. } => (name.as_str(), classifier.kind),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            classifiers,
            [
                ("value", super::super::KlibIrSymbolKind::Class),
                ("T", super::super::KlibIrSymbolKind::TypeParameter),
            ]
        );
    }

    fn member_error(declaration: &[u8]) -> String {
        let strings = declaration_strings();
        let signatures = [
            public_signature(0, 1),
            local_signature(9),
            public_signature(0, 6),
        ];
        let signatures = signatures.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let types = [bytes_field(5, &varint_field(2, symbol(0, CLASS)))];
        let mut file = FileTables {
            strings: &strings,
            signatures: SignatureTable::new(0, &signatures, &strings),
            types: types.iter().map(Vec::as_slice).collect(),
            bodies: Vec::new(),
            file_entries: FileEntryTable::default(),
        };
        TreeDecoder::new(&mut file)
            .member(&Msg::parse(declaration, 0, DECLARATIONS).unwrap())
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn a_multi_field_value_class_with_unpaired_names_and_types_is_an_error() {
        let declaration = multi_field_class(&[3, 5], &[0]);
        // The representation's 7 payload bytes end the declaration: names (4) then types (3).
        let representation = declaration.len() - 7;
        assert_eq!(
            member_error(&declaration),
            format!(
                "invalid KLIB IR irDeclarations.knd at byte {representation}: multi-field value \
                 class has 2 property names and 1 types"
            )
        );
    }

    #[test]
    fn a_class_with_both_value_class_representations_is_an_error() {
        let mut class = declaration_base(symbol(0, CLASS), 0);
        class.extend(varint_field(2, 1));
        let mut inline = varint_field(1, 3);
        inline.extend(varint_field(2, 0));
        class.extend(bytes_field(7, &inline));
        class.extend(bytes_field(9, &[]));
        assert_eq!(
            member_error(&bytes_field(2, &class)),
            "invalid KLIB IR irDeclarations.knd at byte 2: class is both a single-field and a \
             multi-field value class"
        );
    }

    #[test]
    fn a_type_alias_keeps_its_expansion_and_type_parameters() {
        let mut parameter = declaration_base(symbol(1, TYPE_PARAMETER), 0);
        parameter.extend(varint_field(2, 5));
        let mut alias = declaration_base(symbol(3, TYPEALIAS), 1);
        alias.extend(varint_field(2, lattice_of(4, 1)));
        alias.extend(bytes_field(3, &parameter));
        let (arena, member) = decode_member(&bytes_field(12, &alias));
        let KlibIrMember::TypeAlias(alias) = member else {
            panic!("{member:?}");
        };
        assert_eq!(alias.base, expected_base(3, TYPEALIAS, 1));
        assert_eq!(alias.name, "Alias");
        let [parameter] = alias.type_parameters.as_slice() else {
            panic!("{:?}", alias.type_parameters);
        };
        assert_eq!(parameter.base, expected_base(1, TYPE_PARAMETER, 0));
        assert_eq!(parameter.name, "T");
        assert!(parameter.supertypes.is_empty());
        assert!(matches!(
            arena.ty(alias.expanded),
            KlibIrType::Simple { classifier, .. } if classifier == &parameter.base.symbol
        ));
    }

    #[test]
    fn lattice_interleaves_two_ints() {
        // BinaryLattice.encode(5, 3): 5 in the even bits, 3 in the odd bits.
        assert_eq!(lattice(0b01_10_11), (5, 3));
        assert_eq!(lattice(0), (0, 0));
    }
}
