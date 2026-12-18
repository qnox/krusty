//! The serialized tables of one KLIB IR component, kept so declaration trees decode one at a time.
//!
//! Reading a component's per-file tables costs far less than decoding every declaration in them,
//! and most compilations reach a small share of a library's declarations. A [`TreeSource`] owns the
//! tables, and the state a file's decodes share (its signature table's memo, its file entries), so
//! a declaration tree can be decoded the first time something asks for it, in any order.

use std::sync::{Arc, Mutex};

use crate::fx_hash::HashMap;
use crate::klib::KlibArchive;

use super::symbols::{SignatureState, SignatureTable};
use super::tree::KlibIrFileEntry;
use super::tree_decoding::{FileEntryTable, FileTables};
use super::wire::{
    declaration_ranges, entry_ranges, read_declaration_tree_tables, DeclarationTreeTables,
    EntryTable,
};
use super::{file_strings, KlibIrDecodeError};

const FILE_ENTRIES: &str = "fileEntries.knf";
const SIGNATURES: &str = "signatures.knt";
const TYPES: &str = "types.knt";
const BODIES: &str = "bodies.knb";

/// One per-file entry table with the bytes it indexes.
struct OwnedEntries {
    bytes: Vec<u8>,
    ranges: Vec<(usize, usize)>,
}

impl OwnedEntries {
    fn parse(bytes: Vec<u8>, entry: &str) -> Result<Self, KlibIrDecodeError> {
        let ranges = entry_ranges(&bytes, entry)?;
        Ok(Self { bytes, ranges })
    }

    fn view(&self) -> EntryTable<'_> {
        EntryTable::Ranges {
            bytes: &self.bytes,
            ranges: &self.ranges,
        }
    }
}

/// What the decodes of one file share: the signatures and file entries they have already read.
#[derive(Default)]
struct FileState {
    signatures: SignatureState,
    file_entries: HashMap<u32, Arc<KlibIrFileEntry>>,
}

/// One serialized file's tables.
struct FileSource {
    /// The `IrFile` message: the file's package, source and declaration ids.
    header: Vec<u8>,
    strings: Vec<String>,
    signatures: OwnedEntries,
    types: OwnedEntries,
    bodies: OwnedEntries,
    file_entries: Option<OwnedEntries>,
    declarations: Vec<u8>,
    declaration_ranges: HashMap<u64, (usize, usize)>,
    state: Mutex<FileState>,
}

/// The tables of every file of one IR component.
pub(super) struct TreeSource {
    files: Vec<FileSource>,
    inlinable: bool,
}

impl std::fmt::Debug for TreeSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TreeSource")
            .field("files", &self.files.len())
            .field("inlinable", &self.inlinable)
            .finish()
    }
}

impl TreeSource {
    /// Read and index every table of the component, decoding no declaration.
    pub(super) fn open(archive: &KlibArchive, inlinable: bool) -> Result<Self, KlibIrDecodeError> {
        let DeclarationTreeTables {
            files,
            strings,
            mut signatures,
            mut declarations,
            mut bodies,
            mut types,
            file_entries,
        } = read_declaration_tree_tables(archive, inlinable)?;
        let mut file_entries = file_entries.map(|tables| tables.into_iter());
        let mut sources = Vec::with_capacity(files.len());
        for (index, header) in files.into_iter().enumerate() {
            sources.push(FileSource {
                header,
                strings: file_strings(&strings[index])?,
                signatures: OwnedEntries::parse(
                    std::mem::take(&mut signatures[index]),
                    SIGNATURES,
                )?,
                types: OwnedEntries::parse(std::mem::take(&mut types[index]), TYPES)?,
                bodies: OwnedEntries::parse(std::mem::take(&mut bodies[index]), BODIES)?,
                file_entries: file_entries
                    .as_mut()
                    .and_then(Iterator::next)
                    .map(|table| OwnedEntries::parse(table, FILE_ENTRIES))
                    .transpose()?,
                declaration_ranges: declaration_ranges(&declarations[index])?,
                declarations: std::mem::take(&mut declarations[index]),
                state: Mutex::default(),
            });
        }
        Ok(Self {
            files: sources,
            inlinable,
        })
    }

    pub(super) fn file_count(&self) -> usize {
        self.files.len()
    }

    /// The `IrFile` message of `file`.
    pub(super) fn header(&self, file: u32) -> &[u8] {
        &self.files[file as usize].header
    }

    /// The bytes of the declaration `id` of `file`, if the file has one.
    pub(super) fn declaration(&self, file: u32, id: u64) -> Option<&[u8]> {
        let file = &self.files[file as usize];
        let &(start, end) = file.declaration_ranges.get(&id)?;
        Some(&file.declarations[start..end])
    }

    /// Run `read` over `file`'s tables, with the state its earlier decodes left, and keep what it
    /// learns for the next. The file is locked meanwhile, so decodes of one file take turns.
    pub(super) fn with_file<R>(&self, file: u32, read: impl FnOnce(&mut FileTables<'_>) -> R) -> R {
        let source = &self.files[file as usize];
        let mut guard = source
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = std::mem::take(&mut *guard);
        let mut tables = FileTables {
            strings: &source.strings,
            signatures: SignatureTable::resume(
                file,
                source.signatures.view(),
                &source.strings,
                self.inlinable,
                state.signatures,
            ),
            types: source.types.view(),
            bodies: source.bodies.view(),
            file_entries: FileEntryTable {
                encoded: source.file_entries.as_ref().map(OwnedEntries::view),
                decoded: state.file_entries,
            },
        };
        let result = read(&mut tables);
        let FileTables {
            signatures,
            file_entries,
            ..
        } = tables;
        *guard = FileState {
            signatures: signatures.into_state(),
            file_entries: file_entries.decoded,
        };
        result
    }
}
