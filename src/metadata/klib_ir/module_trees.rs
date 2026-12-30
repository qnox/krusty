//! The declaration trees of one KLIB, indexed by the identities bodies link to them under.
//!
//! Opening a module reads the serialized tables and each top-level declaration's structure (see
//! [`super::declaration_facts`]), and indexes the declarations from that. The tree of a
//! declaration, its members and every body below them, is decoded the first time something asks
//! for it, once per module, and shared by every later asker. A tree that fails to decode reports
//! the failure when it is asked for ([`KlibIrModuleTrees::decode_failure`]); the declarations that
//! other trees hold are still answered.
//!
//! A declaration that a body declares (a lambda, a local function or class) is not in the
//! structure the index is built from. It is indexed when the tree holding it is decoded, which is
//! before any body of that tree can name it.

use crate::types::TypeName;
use std::sync::{Arc, Mutex, OnceLock};

use crate::fx_hash::{HashMap, HashSet};
use crate::klib::KlibArchive;
use crate::metadata::function_flags;

use super::class_index::{ClassAt, KlibIrClassIndex};
use super::declaration_facts::{self, PropertyFact, RootFact, TreeFacts};
use super::symbols::{KlibFileLocalOrigin, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use super::tree::{
    KlibIrArena, KlibIrClass, KlibIrClassId, KlibIrFileEntry, KlibIrFunction, KlibIrFunctionId,
    KlibIrMember, KlibIrProperty,
};
use super::tree_decoding::class_scan::declared_classes;
use super::tree_decoding::{decode_declaration, ir_file_header, top_level_signature, Msg};
use super::tree_source::TreeSource;
use super::{KlibIrDeclarationTree, KlibIrDecodeError};
use crate::metadata::id_signature::{KlibDeclarationSignature, KlibPublicIdSignature};

const DECLARATIONS: &str = "irDeclarations.knd";
const FILES: &str = "files.knf";

/// Where the function an index entry names sits in its decoded tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Locator {
    /// The tree's own declaration is the function.
    Root,
    /// The function of the tree serialized under the signature the entry is indexed by.
    Signature,
}

#[derive(Clone, Copy, Debug)]
struct FunctionEntry {
    tree: u32,
    locator: Locator,
    /// The tree's own declaration, or an accessor of the property it declares.
    top_level: bool,
}

/// One top-level declaration: where to decode it from, what its structure declares, and its tree
/// once decoded.
#[derive(Debug)]
struct TreeSlot {
    /// The serialized file this is a top-level declaration of: the file a file-local signature
    /// of that file names.
    file: u32,
    declaration: u64,
    /// The identity a prepared-inline function is looked up under, which is not the signature it
    /// is serialized under.
    root_identity: Option<KlibIrSignature>,
    facts: TreeFacts,
    decoded: OnceLock<Result<KlibIrDeclarationTree, KlibIrDecodeError>>,
}

/// The module's declarations by identity, as its structure declares them.
#[derive(Debug, Default)]
struct StructureIndex {
    /// Functions other modules link to.
    functions: HashMap<KlibIrSignature, FunctionEntry>,
    /// File-local functions, meaningful only inside this library.
    local_functions: HashMap<KlibIrSignature, FunctionEntry>,
    /// File-local classes, meaningful only inside this library, by their tree.
    local_classes: HashMap<KlibIrSignature, u32>,
    /// The entries of `functions` serialized as inline functions, read from the structure.
    inline_functions: HashSet<KlibIrSignature>,
    /// The entries of `functions` with a value parameter serialized with a default value.
    functions_with_defaults: HashSet<KlibIrSignature>,
    classes: KlibIrClassIndex,
}

/// The declarations bodies declare, as the trees decoded so far hold them.
#[derive(Debug, Default)]
struct BodyDeclarations {
    functions: HashMap<KlibIrSignature, FunctionEntry>,
    classes: HashMap<KlibIrSignature, u32>,
    /// The trees decoded so far, in the order they were.
    decoded: Vec<u32>,
    /// The functions a body declares, in the order their trees were decoded.
    function_log: Vec<KlibIrSignature>,
}

/// The file-private functions by the identity a fake override inherits them under, over the
/// functions the structure indexes and the ones the decoded trees have declared so far.
#[derive(Debug, Default)]
struct FilePrivateFunctions {
    structure_indexed: bool,
    /// How many of [`BodyDeclarations::function_log`] this map already covers.
    covered: usize,
    by_identity: HashMap<KlibDeclarationSignature, Vec<KlibIrSignature>>,
}

/// Every declaration tree of one KLIB, with its functions indexed by their linkable identity.
#[derive(Debug, Default)]
pub struct KlibIrModuleTrees {
    /// The tables the trees decode from. `None` for a module built from trees that exist already.
    source: Option<Arc<TreeSource>>,
    slots: Vec<TreeSlot>,
    /// The package each serialized file declares, by file index.
    packages: Vec<Vec<String>>,
    /// The ordinary file entry of each serialized file, by file index.
    source_files: Vec<Option<Arc<KlibIrFileEntry>>>,
    file_annotations: Vec<Vec<KlibIrSymbol>>,
    index: StructureIndex,
    body_declarations: Mutex<BodyDeclarations>,
    file_private_functions: Mutex<FilePrivateFunctions>,
    /// The publicly signed classes of `index.local_classes` by classifier name, so that a type
    /// name is looked up once rather than compared against every class the library serializes.
    public_local_class_names: OnceLock<HashMap<TypeName, KlibIrSignature>>,
    /// See [`Self::local_class_supertypes`].
    local_class_supertypes: OnceLock<Result<Vec<KlibPublicIdSignature>, KlibIrDecodeError>>,
}

/// What opening one serialized file found.
struct FileScan {
    package: Vec<String>,
    source: Option<Arc<KlibIrFileEntry>>,
    annotations: Vec<KlibIrSymbol>,
    declarations: Vec<(u64, Option<KlibIrSignature>, TreeFacts)>,
}

impl KlibIrModuleTrees {
    /// Open the component's tables and index its declarations, decoding no tree. A declaration
    /// whose own identity `keep` rejects is left out.
    pub(super) fn open(
        archive: &KlibArchive,
        inlinable: bool,
        mut keep: impl FnMut(&KlibIrSignature) -> bool,
    ) -> Result<Self, KlibIrDecodeError> {
        crate::wide_stack::on_wide_stack(|| {
            let source = TreeSource::open(archive, inlinable)?;
            let mut module = Self::default();
            for file in 0..source.file_count() {
                let file = u32::try_from(file).expect("file count fits u32");
                let scan = source.with_file(file, |tables| {
                    let header = ir_file_header(tables, source.header(file))?;
                    let mut declarations = Vec::new();
                    for id in header.declarations {
                        let bytes = source.declaration(file, id).ok_or_else(|| {
                            KlibIrDecodeError::malformed(
                                FILES,
                                0,
                                format!("references absent declaration id {id}"),
                            )
                        })?;
                        let msg = Msg::parse(bytes, 0, DECLARATIONS)?;
                        // A prepared declaration table is keyed by the original public identity,
                        // while the copied function's own symbol is a private Composite(File,
                        // Public) identity. The table key is therefore both the filter input and
                        // the provider's external join key.
                        let table_identity = inlinable
                            .then(|| tables.signatures.declaration_identity(id))
                            .transpose()?;
                        let identity = match &table_identity {
                            Some(identity) => identity.clone(),
                            None => top_level_signature(tables, &msg)?,
                        };
                        if !keep(&identity) {
                            continue;
                        }
                        let facts = declaration_facts::scan(tables, &msg)?;
                        let root_identity =
                            table_identity.filter(|_| matches!(facts.root, RootFact::Function));
                        declarations.push((id, root_identity, facts));
                    }
                    Ok::<_, KlibIrDecodeError>(FileScan {
                        package: header.package,
                        source: header.source,
                        annotations: header.annotations,
                        declarations,
                    })
                })?;
                module.packages.push(scan.package);
                module
                    .source_files
                    .push(if inlinable { None } else { scan.source });
                module.file_annotations.push(scan.annotations);
                for (declaration, root_identity, facts) in scan.declarations {
                    module.slots.push(TreeSlot {
                        file,
                        declaration,
                        root_identity,
                        facts,
                        decoded: OnceLock::new(),
                    });
                }
            }
            module.index = StructureIndex::build(&module.slots)?;
            module.source = Some(Arc::new(source));
            Ok(module)
        })
    }

    /// Every tree of the module decoded, or the first failure.
    pub(super) fn decoded_in_full(self) -> Result<Self, KlibIrDecodeError> {
        for index in 0..self.slots.len() {
            self.tree(index);
        }
        match self
            .slots
            .iter()
            .position(|slot| matches!(slot.decoded.get(), Some(Err(_))))
        {
            None => Ok(self),
            Some(failed) => {
                let slot = self.slots.into_iter().nth(failed).expect("a failed slot");
                Err(slot
                    .decoded
                    .into_inner()
                    .and_then(Result::err)
                    .expect("the slot failed"))
            }
        }
    }

    /// Index trees built by hand, as opening indexes the trees it reads.
    #[cfg(test)]
    pub(crate) fn from_trees(trees: Vec<KlibIrDeclarationTree>) -> Result<Self, KlibIrDecodeError> {
        let mut module = Self::default();
        for tree in trees {
            module.slots.push(TreeSlot {
                file: 0,
                declaration: 0,
                root_identity: None,
                facts: declaration_facts::of_tree(&tree),
                decoded: OnceLock::from(Ok(tree)),
            });
        }
        module.index = StructureIndex::build(&module.slots)?;
        Ok(module)
    }

    /// The decoded trees themselves, to rebuild a module from rewritten copies.
    #[cfg(test)]
    pub(crate) fn into_trees(self) -> Vec<KlibIrDeclarationTree> {
        self.slots
            .into_iter()
            .map(|slot| {
                slot.decoded
                    .into_inner()
                    .expect("the tree is decoded")
                    .expect("the tree decoded")
            })
            .collect()
    }

    // ---- decoding -----------------------------------------------------------------------

    /// The tree at `index`, decoded now if nothing has. `None` when it does not decode; the
    /// failure stays with the tree ([`Self::decode_failure`]).
    fn tree(&self, index: usize) -> Option<&KlibIrDeclarationTree> {
        let slot = &self.slots[index];
        slot.decoded
            .get_or_init(|| self.decode(index, slot))
            .as_ref()
            .ok()
    }

    fn decode(
        &self,
        index: usize,
        slot: &TreeSlot,
    ) -> Result<KlibIrDeclarationTree, KlibIrDecodeError> {
        let source = self
            .source
            .as_ref()
            .expect("a module without tables holds every tree decoded");
        let bytes = source
            .declaration(slot.file, slot.declaration)
            .expect("the declaration was indexed from these tables");
        let tree = crate::wide_stack::on_wide_stack(|| {
            source.with_file(slot.file, |tables| decode_declaration(tables, bytes))
        })?;
        self.record_body_declarations(index, &tree)?;
        Ok(tree)
    }

    /// Index what the body of the freshly decoded `tree` declares, beside what its structure
    /// declares.
    fn record_body_declarations(
        &self,
        index: usize,
        tree: &KlibIrDeclarationTree,
    ) -> Result<(), KlibIrDecodeError> {
        let tree_index = u32::try_from(index).expect("tree count fits u32");
        let mut declared = self
            .body_declarations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for function in &tree.arena.functions {
            let signature = &function.base.symbol.signature;
            if !matches!(signature, KlibIrSignature::FileLocal { .. })
                || self.index.local_functions.contains_key(signature)
            {
                continue;
            }
            let entry = FunctionEntry {
                tree: tree_index,
                locator: Locator::Signature,
                top_level: false,
            };
            if let Some(previous) = declared.functions.insert(signature.clone(), entry) {
                return Err(duplicate(previous.tree, tree_index, signature));
            }
            declared.function_log.push(signature.clone());
        }
        for class in &tree.arena.classes {
            let signature = &class.base.symbol.signature;
            if class.base.symbol.kind != KlibIrSymbolKind::Class
                || !matches!(signature, KlibIrSignature::FileLocal { .. })
                || self.index.local_classes.contains_key(signature)
            {
                continue;
            }
            if let Some(previous) = declared.classes.insert(signature.clone(), tree_index) {
                return Err(duplicate(previous, tree_index, signature));
            }
        }
        declared.decoded.push(tree_index);
        Ok(())
    }

    /// The failure of a tree that did not decode when asked for, if one did not.
    pub fn decode_failure(&self) -> Option<&KlibIrDecodeError> {
        self.slots
            .iter()
            .find_map(|slot| {
                slot.decoded
                    .get()
                    .and_then(|decoded| decoded.as_ref().err())
            })
            .or_else(|| {
                self.local_class_supertypes
                    .get()
                    .and_then(|read| read.as_ref().err())
            })
    }

    /// The public classes the file-local classes of this library directly name as supertypes, a
    /// class listed once for each class naming it. A body can declare such a class, so every body
    /// is read, once per module, but no tree is built or kept. Empty when a declaration does not
    /// decode, which [`Self::decode_failure`] then reports.
    pub(crate) fn local_class_supertypes(&self) -> &[KlibPublicIdSignature] {
        self.local_class_supertypes
            .get_or_init(|| crate::wide_stack::on_wide_stack(|| self.read_local_class_supertypes()))
            .as_deref()
            .unwrap_or_default()
    }

    fn read_local_class_supertypes(&self) -> Result<Vec<KlibPublicIdSignature>, KlibIrDecodeError> {
        let mut supertypes = Vec::new();
        let Some(source) = self.source.as_ref() else {
            // A module built from trees already holds every class it declares.
            for (arena, class) in self.local_classes() {
                supertypes.extend(
                    class
                        .supertypes
                        .iter()
                        .filter_map(|&ty| arena.public_class(ty))
                        .cloned(),
                );
            }
            return Ok(supertypes);
        };
        for slot in &self.slots {
            let bytes = source
                .declaration(slot.file, slot.declaration)
                .expect("the declaration was indexed from these tables");
            let classes = source.with_file(slot.file, |tables| declared_classes(tables, bytes))?;
            for class in classes {
                let signature = &class.symbol.signature;
                if class.symbol.kind == KlibIrSymbolKind::Class
                    && (matches!(signature, KlibIrSignature::FileLocal { .. })
                        || self.index.local_classes.contains_key(signature))
                {
                    supertypes.extend(class.public_supertypes);
                }
            }
        }
        Ok(supertypes)
    }

    /// How many trees have been decoded.
    pub fn decoded_tree_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.decoded.get().is_some())
            .count()
    }

    pub fn tree_count(&self) -> usize {
        self.slots.len()
    }

    /// Every tree, decoding the ones nothing has asked for. A caller that can name what it needs
    /// asks for that instead.
    pub fn trees(&self) -> impl Iterator<Item = &KlibIrDeclarationTree> {
        (0..self.slots.len()).filter_map(|index| self.tree(index))
    }

    // ---- functions ----------------------------------------------------------------------

    fn function_entry(&self, signature: &KlibIrSignature) -> Option<FunctionEntry> {
        self.index.functions.get(signature).copied()
    }

    fn local_function_entry(&self, signature: &KlibIrSignature) -> Option<FunctionEntry> {
        self.index
            .local_functions
            .get(signature)
            .copied()
            .or_else(|| {
                self.locked_body_declarations()
                    .functions
                    .get(signature)
                    .copied()
            })
    }

    fn locked_body_declarations(&self) -> std::sync::MutexGuard<'_, BodyDeclarations> {
        self.body_declarations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The function `entry` names, which is indexed under `signature`.
    fn resolve_function(
        &self,
        entry: FunctionEntry,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let tree = self.tree(entry.tree as usize)?;
        let id = match (entry.locator, &tree.declaration) {
            (Locator::Root, KlibIrMember::Function(id)) => *id,
            (Locator::Root, _) => return None,
            (Locator::Signature, _) => KlibIrFunctionId(
                u32::try_from(
                    tree.arena
                        .functions
                        .iter()
                        .position(|function| &function.base.symbol.signature == signature)?,
                )
                .expect("arena fits u32"),
            ),
        };
        Some((&tree.arena, tree.arena.function(id)))
    }

    /// The function another module links to under `signature`, with the arena that owns it.
    /// Only public and public-accessor identities are indexed: a file-local identity has no
    /// meaning in another library, and is answered by [`Self::local_function`] for its own.
    pub fn function(&self, signature: &KlibIrSignature) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        self.resolve_function(self.function_entry(signature)?, signature)
    }

    /// Annotation constructors of the ordinary serialized file owning this function.
    pub(crate) fn function_file_annotations(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<&[KlibIrSymbol]> {
        let entry = match signature {
            KlibIrSignature::FileLocal { .. } => self.local_function_entry(signature),
            _ => self.function_entry(signature),
        }?;
        self.file_annotations
            .get(self.slots[entry.tree as usize].file as usize)
            .map(Vec::as_slice)
    }

    /// The exact property group declaring this getter. The getter is matched by its indexed
    /// declaration and occupied slot, not by the spelling of an accessor's function.
    pub(crate) fn property_declaring_getter(
        &self,
        getter: &crate::metadata::id_signature::KlibAccessorIdSignature,
    ) -> Option<(&KlibIrArena, &KlibIrProperty)> {
        let identity = KlibIrSignature::Accessor(getter.clone());
        let entry = self.function_entry(&identity)?;
        let (arena, function) = self.resolve_function(entry, &identity)?;
        let group = KlibIrSignature::Public(getter.property().clone());
        let declares = |property: &KlibIrProperty| {
            property.base.symbol.kind == KlibIrSymbolKind::Property
                && property.base.symbol.signature == group
                && property
                    .getter
                    .is_some_and(|id| std::ptr::eq(arena.function(id), function))
        };
        let tree = self.tree(entry.tree as usize)?;
        if let KlibIrMember::Property(property) = &tree.declaration {
            return declares(property).then_some((&tree.arena, property));
        }
        let mut found = None;
        for (class_arena, class, declared) in self.classes_declaring_function(&identity) {
            if !std::ptr::eq(class_arena, arena) || !std::ptr::eq(declared, function) {
                continue;
            }
            for member in &class.members {
                if let KlibIrMember::Property(property) = member {
                    if declares(property) && found.replace((class_arena, property)).is_some() {
                        return None;
                    }
                }
            }
        }
        found
    }

    /// The exact function root declared under a file-local slot. Accessor slots and nested
    /// functions can also be file-local, but never declare a top-level host function.
    pub(crate) fn file_private_function_root(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let entry = self.local_function_entry(signature)?;
        (entry.locator == Locator::Root).then(|| self.resolve_function(entry, signature))?
    }

    /// The original source file of a function indexed under `signature`, including a prepared
    /// function whose body lives in the prepared component's synthetic file.
    pub fn function_source_file(&self, signature: &KlibIrSignature) -> Option<&KlibIrFileEntry> {
        let entry = self
            .function_entry(signature)
            .or_else(|| self.local_function_entry(signature))?;
        let (_, function) = self.resolve_function(entry, signature)?;
        let file = self.slots[entry.tree as usize].file as usize;
        function
            .prepared_inline_file
            .as_deref()
            .or_else(|| self.source_files.get(file)?.as_deref())
    }

    /// The file-local function this library serializes under `signature`.
    pub(crate) fn local_function(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        self.resolve_function(self.local_function_entry(signature)?, signature)
    }

    /// The top-level function private to its file that a body of this module calls under the
    /// file-local `signature`: the declaration of its own tree, or an accessor of the top-level
    /// property its tree declares, not a member or a local function.
    pub fn file_private_function(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let entry = self.local_function_entry(signature)?;
        entry
            .top_level
            .then(|| self.resolve_function(entry, signature))?
    }

    /// The function private to its file under the file-local `signature` that its tree declares:
    /// the top-level declaration or accessor of [`Self::file_private_function`], or a member of
    /// the class the tree declares or of a class nested in it. A function local to a body, a
    /// lambda's included, is declared by none of them.
    pub(crate) fn file_local_declared_function(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrFunction)> {
        let entry = self.local_function_entry(signature)?;
        let (arena, function) = self.resolve_function(entry, signature)?;
        let tree = self.tree(entry.tree as usize)?;
        let id = KlibIrFunctionId(
            u32::try_from(
                arena
                    .functions
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, function))?,
            )
            .expect("arena fits u32"),
        );
        (entry.top_level || tree.declaration.declares_class_member(&tree.arena, id))
            .then_some((arena, function))
    }

    /// The serialized file whose top-level declaration, or top-level property accessor, is the
    /// function this module serializes under `signature`. `None` for a member, a local function
    /// or a signature the module does not serialize.
    pub(crate) fn top_level_file(&self, signature: &KlibIrSignature) -> Option<u32> {
        let entry = match signature {
            KlibIrSignature::FileLocal { .. } => self.local_function_entry(signature),
            KlibIrSignature::Public(_)
            | KlibIrSignature::Accessor(_)
            | KlibIrSignature::TypeParameter { .. } => self.function_entry(signature),
        }?;
        entry
            .top_level
            .then(|| self.slots[entry.tree as usize].file)
    }

    /// The package segments of the serialized file `file` (`IrFile.fq_name`).
    pub(crate) fn file_package(&self, file: u32) -> Option<&[String]> {
        self.packages.get(file as usize).map(Vec::as_slice)
    }

    pub fn function_count(&self) -> usize {
        self.index.functions.len()
    }

    /// Whether [`Self::function`] answers for `signature`, without decoding its tree.
    pub fn declares_function(&self, signature: &KlibIrSignature) -> bool {
        self.index.functions.contains_key(signature)
    }

    /// Whether the function [`Self::function`] answers for under `signature` is serialized as an
    /// inline function, read from the structure without decoding its tree. `None` when the module
    /// declares no such function.
    pub fn is_inline_function(&self, signature: &KlibIrSignature) -> Option<bool> {
        self.declares_function(signature)
            .then(|| self.index.inline_functions.contains(signature))
    }

    /// Whether a value parameter of the function [`Self::function`] answers for under `signature`
    /// is serialized with a default value, read from the structure without decoding its tree.
    /// `None` when the module declares no such function.
    pub fn has_parameter_defaults(&self, signature: &KlibIrSignature) -> Option<bool> {
        self.declares_function(signature)
            .then(|| self.index.functions_with_defaults.contains(signature))
    }

    /// The linkable identity of every function [`Self::function`] answers for.
    pub fn function_signatures(&self) -> impl Iterator<Item = &KlibIrSignature> {
        self.index.functions.keys()
    }

    /// The functions the structure of the module declares that carry an annotation whose
    /// constructor `wanted` accepts, with their arenas. Only the trees of those functions are
    /// decoded.
    pub(crate) fn functions_annotated(
        &self,
        wanted: impl Fn(&KlibIrSignature) -> bool,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrFunction)> {
        let mut found = Vec::new();
        for (index, slot) in self.slots.iter().enumerate() {
            for (position, function) in slot.facts.functions.iter().enumerate() {
                if function.annotations.iter().any(&wanted) {
                    let root = position == 0 && matches!(slot.facts.root, RootFact::Function);
                    found.push((
                        FunctionEntry {
                            tree: u32::try_from(index).expect("tree count fits u32"),
                            locator: if root {
                                Locator::Root
                            } else {
                                Locator::Signature
                            },
                            top_level: function.top_level,
                        },
                        function.signature.clone(),
                    ));
                }
            }
        }
        found
            .into_iter()
            .filter_map(move |(entry, signature)| self.resolve_function(entry, &signature))
    }

    /// The public functions this library serializes with `@ExportForCppRuntime(symbol)` for a
    /// `symbol` of `symbols`, ordered by symbol and then by declaration. Only the trees of the
    /// functions carrying that annotation are decoded.
    pub(crate) fn runtime_exports(&self, symbols: &HashSet<String>) -> Vec<&KlibIrSignature> {
        let mut found = self
            .functions_annotated(|constructor| {
                crate::klib_libraries::names_annotation(
                    constructor,
                    &["kotlin", "native", "internal"],
                    &["ExportForCppRuntime", "<init>"],
                )
            })
            .filter_map(|(arena, function)| {
                let symbol = crate::klib_libraries::runtime_export_symbol(arena, function)?;
                let signature = self
                    .index
                    .functions
                    .get_key_value(&function.base.symbol.signature)?
                    .0;
                symbols.contains(symbol).then_some((symbol, signature))
            })
            .collect::<Vec<_>>();
        // Declaration order is the order the structure lists the functions in, which a stable
        // sort by symbol keeps.
        found.sort_by_key(|&(symbol, _)| symbol);
        found.into_iter().map(|(_, signature)| signature).collect()
    }

    // ---- properties ---------------------------------------------------------------------

    /// The top-level properties whose structure `wanted` accepts, each with the serialized file
    /// it is declared in and its decoded tree. Only those trees are decoded.
    pub(crate) fn property_trees(
        &self,
        wanted: impl Fn(&PropertyFact) -> bool,
    ) -> impl Iterator<Item = (u32, &KlibIrDeclarationTree)> {
        self.slots
            .iter()
            .enumerate()
            .filter(move |(_, slot)| {
                matches!(&slot.facts.root, RootFact::Property(property) if wanted(property))
            })
            .filter_map(|(index, slot)| Some((slot.file, self.tree(index)?)))
    }

    /// What the structure of every top-level property says, with the serialized file it is in.
    pub(crate) fn property_facts(&self) -> impl Iterator<Item = (u32, &PropertyFact)> {
        self.slots.iter().filter_map(|slot| match &slot.facts.root {
            RootFact::Property(property) => Some((slot.file, property.as_ref())),
            RootFact::Function | RootFact::Class | RootFact::Other => None,
        })
    }

    // ---- classes ------------------------------------------------------------------------

    fn local_class_tree(&self, signature: &KlibIrSignature) -> Option<u32> {
        self.index
            .local_classes
            .get(signature)
            .copied()
            .or_else(|| {
                self.locked_body_declarations()
                    .classes
                    .get(signature)
                    .copied()
            })
    }

    /// The class of the tree at `tree` serialized under the file-local `signature`.
    fn local_class_in(
        &self,
        tree: u32,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, KlibIrClassId)> {
        let tree = self.tree(tree as usize)?;
        let class = tree.arena.classes.iter().position(|class| {
            class.base.symbol.kind == KlibIrSymbolKind::Class
                && &class.base.symbol.signature == signature
        })?;
        Some((
            &tree.arena,
            KlibIrClassId(u32::try_from(class).expect("arena fits u32")),
        ))
    }

    /// The file-local class this library serializes under `signature`.
    pub(crate) fn local_class(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let (arena, class) = self.local_class_in(self.local_class_tree(signature)?, signature)?;
        Some((arena, arena.class(class)))
    }

    /// The signature of every file-local class this library serializes.
    pub(crate) fn local_class_signatures(&self) -> Vec<KlibIrSignature> {
        self.index
            .local_classes
            .keys()
            .cloned()
            .chain(self.locked_body_declarations().classes.keys().cloned())
            .collect()
    }

    /// The publicly signed class this library keeps to itself whose classifier is `name`; the
    /// first, when several are. A class with a file-local signature has no public name.
    pub(crate) fn public_local_class_named(
        &self,
        name: TypeName,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let names = self.public_local_class_names.get_or_init(|| {
            let mut names = HashMap::default();
            for signature in self.index.local_classes.keys() {
                let KlibIrSignature::Public(public) = signature else {
                    continue;
                };
                if let Ok(name) = super::semantic_types::classifier_name(public) {
                    names.entry(name).or_insert_with(|| signature.clone());
                }
            }
            names
        });
        self.local_class(names.get(&name)?)
    }

    /// The file-local class this library serializes whose signature `wanted` accepts; the first,
    /// when several are.
    #[cfg(test)]
    pub(crate) fn local_class_where(
        &self,
        wanted: impl Fn(&KlibIrSignature) -> bool,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let found = self
            .index
            .local_classes
            .keys()
            .find(|signature| wanted(signature))
            .cloned()
            .or_else(|| {
                self.locked_body_declarations()
                    .classes
                    .keys()
                    .find(|signature| wanted(signature))
                    .cloned()
            })?;
        self.local_class(&found)
    }

    /// Every file-local class this library serializes, with the arena that owns it.
    pub(crate) fn local_classes(&self) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.local_class_signatures()
            .into_iter()
            .filter_map(move |signature| self.local_class(&signature))
    }

    /// The package of the class private to its file that this library serializes under the
    /// file-local `signature`, the names of the classes it is nested in, outermost first, and
    /// the class itself. A top-level class has no enclosing names. A class local to a body is
    /// not one.
    pub(crate) fn file_private_class(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<(&[String], Vec<&str>, &KlibIrClass)> {
        let KlibIrSignature::FileLocal { file, .. } = signature else {
            return None;
        };
        let (arena, class) = self.local_class_in(self.local_class_tree(signature)?, signature)?;
        let tree = self.tree(self.local_class_tree(signature)? as usize)?;
        let KlibIrMember::Class(top) = tree.declaration else {
            return None;
        };
        let mut enclosing = Vec::new();
        if !super::tree_decoding::nested_class_path(arena, top, class, &mut enclosing) {
            return None;
        }
        let package = self.file_package(*file)?;
        Some((package, enclosing, arena.class(class)))
    }

    /// The class private to the serialized file `file` whose file-private identity has the paths
    /// `path`. `None` unless exactly one class has them.
    pub(crate) fn file_private_class_at(
        &self,
        file: u32,
        path: &crate::metadata::id_signature::KlibDeclarationPath,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        self.file_private_class_in(file, path)
    }

    fn file_private_class_in(
        &self,
        file: u32,
        path: &crate::metadata::id_signature::KlibDeclarationPath,
    ) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let mut found = None;
        for signature in self.local_class_signatures() {
            if !matches!(&signature, KlibIrSignature::FileLocal { file: owner, .. } if *owner == file)
                || !matches!(
                    self.file_private_identity(&signature),
                    Some(KlibDeclarationSignature::Public(class))
                        if class.declaration_path() == *path
                )
            {
                continue;
            }
            if let Some(class) = self.local_class(&signature) {
                if found.replace(class).is_some() {
                    return None;
                }
            }
        }
        found
    }

    /// The class at `at`, with the arena that owns it.
    pub(crate) fn class_at(&self, at: &ClassAt) -> Option<(&KlibIrArena, &KlibIrClass)> {
        let tree = self.tree(at.tree as usize)?;
        let arena = &tree.arena;
        let mut class = match &tree.declaration {
            KlibIrMember::Class(class) => *class,
            KlibIrMember::EnumEntry(entry) => entry.class?,
            _ => return None,
        };
        for step in &at.path {
            class = match arena.class(class).members.get(*step as usize)? {
                KlibIrMember::Class(nested) => *nested,
                KlibIrMember::EnumEntry(entry) => entry.class?,
                _ => return None,
            };
        }
        Some((arena, arena.class(class)))
    }

    /// Every class serialized under `signature`, including enum-entry classes and the classes
    /// nested in them.
    pub(crate) fn classes_with_signature(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.index
            .classes
            .with_signature(signature)
            .iter()
            .filter_map(|at| self.class_at(at))
    }

    /// Every class that directly declares a function, constructor or property accessor under
    /// `signature`, with that function.
    pub(crate) fn classes_declaring_function(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass, &KlibIrFunction)> {
        let signature = signature.clone();
        self.index
            .classes
            .declaring_function(&signature)
            .iter()
            .filter_map(move |at| {
                let (arena, class) = self.class_at(at)?;
                let function = class.members.iter().find_map(|member| {
                    let accessors = match member {
                        KlibIrMember::Function(id) => [Some(*id), None],
                        KlibIrMember::Property(property) => [property.getter, property.setter],
                        _ => return None,
                    };
                    accessors
                        .into_iter()
                        .flatten()
                        .map(|id| arena.function(id))
                        .find(|function| function.base.symbol.signature == signature)
                })?;
                Some((arena, class, function))
            })
    }

    /// Every class that directly declares the enum entry `signature`.
    pub(crate) fn classes_declaring_enum_entry(
        &self,
        signature: &KlibIrSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.index
            .classes
            .declaring_enum_entry(signature)
            .iter()
            .filter_map(|at| self.class_at(at))
    }

    /// Every public class, outside enum entries, whose paths are `member`'s owner path, by handle.
    pub(crate) fn class_handles_owning_member(
        &self,
        member: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> impl Iterator<Item = ClassAt> + '_ {
        self.index.classes.owning_member(member).iter().cloned()
    }

    /// Every public class, outside enum entries, serialized under `class`'s package and
    /// declaration paths, by handle.
    pub(crate) fn class_handles_at_path(
        &self,
        class: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> impl Iterator<Item = ClassAt> + '_ {
        self.index.classes.at_path(class).iter().cloned()
    }

    /// Every public class, outside enum entries, serialized under `class`'s package and
    /// declaration paths. The caller checks the rest of the identity.
    pub(crate) fn classes_at_path(
        &self,
        class: &crate::metadata::id_signature::KlibPublicIdSignature,
    ) -> impl Iterator<Item = (&KlibIrArena, &KlibIrClass)> {
        self.index
            .classes
            .at_path(class)
            .iter()
            .filter_map(|at| self.class_at(at))
    }

    // ---- signature tables ---------------------------------------------------------------

    /// What the serialized file-local `signature` records beside its table slot.
    pub(crate) fn file_local_origin(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<KlibFileLocalOrigin> {
        let KlibIrSignature::FileLocal { file, slot } = signature else {
            return None;
        };
        self.source
            .as_ref()?
            .with_file(*file, |tables| tables.signatures.origin_of(*slot))
            .ok()?
    }

    /// The public or accessor identity the file-private `signature` (`Composite(File, Public)`
    /// or `Composite(File, Accessor)`) scopes to its file: the identity of a declaration private
    /// to its file, or of a member or property accessor of a class private to its file,
    /// including a fake override no declaration defines.
    pub(crate) fn file_private_identity(
        &self,
        signature: &KlibIrSignature,
    ) -> Option<KlibDeclarationSignature> {
        let KlibIrSignature::FileLocal { file, slot } = signature else {
            return None;
        };
        self.source
            .as_ref()?
            .with_file(*file, |tables| {
                tables.signatures.file_private_identity_of(*slot)
            })
            .ok()?
    }

    /// The file-local signature of the one function this library serializes whose identity is
    /// `identity`: the declaration a fake override of that identity inherits. `None` when no
    /// function, or several, have it.
    pub(crate) fn file_private_function_signature(
        &self,
        identity: &KlibDeclarationSignature,
    ) -> Option<KlibIrSignature> {
        let mut known = self
            .file_private_functions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut pending = Vec::new();
        if !known.structure_indexed {
            known.structure_indexed = true;
            pending.extend(self.index.local_functions.keys().cloned());
        }
        {
            let declared = self.locked_body_declarations();
            pending.extend(declared.function_log[known.covered..].iter().cloned());
            known.covered = declared.function_log.len();
        }
        for signature in pending {
            if let Some(identity) = self.file_private_identity(&signature) {
                known
                    .by_identity
                    .entry(identity)
                    .or_default()
                    .push(signature);
            }
        }
        match known.by_identity.get(identity)?.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        }
    }
}

fn duplicate(previous: u32, tree: u32, signature: &KlibIrSignature) -> KlibIrDecodeError {
    KlibIrDecodeError::malformed(
        DECLARATIONS,
        0,
        format!("declaration trees {previous} and {tree} both define {signature:?}"),
    )
}

impl StructureIndex {
    fn build(slots: &[TreeSlot]) -> Result<Self, KlibIrDecodeError> {
        let mut index = Self::default();
        for (tree, slot) in slots.iter().enumerate() {
            let tree = u32::try_from(tree).expect("tree count fits u32");
            for (position, function) in slot.facts.functions.iter().enumerate() {
                let root = position == 0 && matches!(slot.facts.root, RootFact::Function);
                let entry = FunctionEntry {
                    tree,
                    locator: if root {
                        Locator::Root
                    } else {
                        Locator::Signature
                    },
                    top_level: function.top_level,
                };
                let local = matches!(function.signature, KlibIrSignature::FileLocal { .. });
                let identity = match (&slot.root_identity, root) {
                    (Some(identity), true) => Some(identity),
                    _ => None,
                };
                // A prepared function is looked up under the identity of its table entry; the
                // signature it is serialized under names it only inside its own file.
                if local || identity.is_none() {
                    let table = if local {
                        &mut index.local_functions
                    } else {
                        &mut index.functions
                    };
                    if let Some(previous) = table.insert(function.signature.clone(), entry) {
                        return Err(duplicate(previous.tree, tree, &function.signature));
                    }
                    if !local && function.flags & function_flags::IS_INLINE != 0 {
                        index.inline_functions.insert(function.signature.clone());
                    }
                    if !local && function.parameter_defaults {
                        index
                            .functions_with_defaults
                            .insert(function.signature.clone());
                    }
                }
                if let Some(identity) = identity {
                    if let Some(previous) = index.functions.insert(identity.clone(), entry) {
                        return Err(duplicate(previous.tree, tree, identity));
                    }
                    if function.flags & function_flags::IS_INLINE != 0 {
                        index.inline_functions.insert(identity.clone());
                    }
                    if function.parameter_defaults {
                        index.functions_with_defaults.insert(identity.clone());
                    }
                }
            }
            for class in &slot.facts.classes {
                if class.symbol.kind == KlibIrSymbolKind::Class
                    && matches!(class.symbol.signature, KlibIrSignature::FileLocal { .. })
                {
                    if let Some(previous) = index
                        .local_classes
                        .insert(class.symbol.signature.clone(), tree)
                    {
                        return Err(duplicate(previous, tree, &class.symbol.signature));
                    }
                }
            }
        }
        index.index_private_classes(slots)?;
        index.classes = KlibIrClassIndex::of(slots.iter().enumerate().map(|(tree, slot)| {
            (
                u32::try_from(tree).expect("tree count fits u32"),
                &slot.facts,
            )
        }));
        Ok(index)
    }

    /// A class nested in a private class, or private itself, is linkable only by the bodies of
    /// the library that declares it, as a file-local class is: no consumer names it, and no
    /// provider publishes it. It is indexed with the file-local declarations, together with its
    /// constructors and members, under the public signatures it serializes.
    fn index_private_classes(&mut self, slots: &[TreeSlot]) -> Result<(), KlibIrDecodeError> {
        let mut classes = Vec::new();
        let mut functions = Vec::new();
        for (tree, slot) in slots.iter().enumerate() {
            let tree = u32::try_from(tree).expect("tree count fits u32");
            for class in &slot.facts.classes {
                if class.in_enum_entry
                    || !class.private
                    || class.symbol.kind != KlibIrSymbolKind::Class
                    || !matches!(class.symbol.signature, KlibIrSignature::Public(_))
                {
                    continue;
                }
                classes.push((class.symbol.signature.clone(), tree));
                for signature in &class.functions {
                    // A file-local member is already indexed by its own signature.
                    if !matches!(signature, KlibIrSignature::FileLocal { .. }) {
                        functions.push((signature.clone(), tree));
                    }
                }
            }
        }
        for (signature, tree) in classes {
            if let Some(previous) = self.local_classes.insert(signature.clone(), tree) {
                return Err(duplicate(previous, tree, &signature));
            }
        }
        for (signature, tree) in functions {
            let entry = FunctionEntry {
                tree,
                locator: Locator::Signature,
                top_level: false,
            };
            if let Some(previous) = self.local_functions.insert(signature.clone(), entry) {
                return Err(duplicate(previous.tree, tree, &signature));
            }
        }
        Ok(())
    }
}

// The eager readers: every tree of the component, decoded before the module is returned.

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
    KlibIrModuleTrees::open(archive, true, |_| true)?.decoded_in_full()
}

/// Decode only the prepared inline declarations whose exact identity `keep` accepts. Rejected
/// declarations cost only reading their top-level identity; their types, members and bodies are
/// never decoded.
pub fn read_inlinable_declaration_trees_where(
    archive: &KlibArchive,
    keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    KlibIrModuleTrees::open(archive, true, keep)?.decoded_in_full()
}

/// Decode the top-level declaration trees whose own identity `keep` accepts. A declaration that is
/// left out costs only reading its identity; its members and bodies are never decoded.
pub fn read_declaration_trees_where(
    archive: &KlibArchive,
    keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    KlibIrModuleTrees::open(archive, false, keep)?.decoded_in_full()
}

/// Open Kotlin 2.4's prepared-inline-function component, keeping the declarations whose identity
/// `keep` accepts and decoding each tree the first time something asks for it, as
/// [`open_declaration_trees`] opens the ordinary component.
pub(crate) fn open_inlinable_declaration_trees_where(
    archive: &KlibArchive,
    keep: impl FnMut(&KlibIrSignature) -> bool,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    KlibIrModuleTrees::open(archive, true, keep)
}

/// Open a KLIB's ordinary IR, decoding each declaration tree the first time something asks for
/// it. A tree that does not decode reports its failure then ([`KlibIrModuleTrees::decode_failure`]).
pub fn open_declaration_trees(
    archive: &KlibArchive,
) -> Result<KlibIrModuleTrees, KlibIrDecodeError> {
    KlibIrModuleTrees::open(archive, false, |_| true)
}

#[cfg(test)]
mod body_local_function_tests;
#[cfg(test)]
mod tests;
