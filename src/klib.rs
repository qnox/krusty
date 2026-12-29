//! KLIB container reading: the platform-independent half of Kotlin library ingestion.
//!
//! A `.klib` is Kotlin's non-JVM library format and the symbol source every non-JVM target reads —
//! Native, JS and wasm all consume the same container. That is why the reader lives in the core and
//! not under a backend: the container layout, its manifest and its `linkdata` package fragments are
//! identical across targets, and only what a backend *does* with a decoded declaration differs.
//!
//! Two on-disk shapes are the same library. The Kotlin/JS and Kotlin/wasm distributions ship each
//! klib as a single zip file (`lib/kotlin-stdlib-js.klib`); the Kotlin/Native distribution ships its
//! klibs UNPACKED, as directories (`klib/common/stdlib/default/...`). A reader that understood only
//! zips would find no stdlib at all on a Native distribution, so [`KlibArchive`] abstracts over both
//! and its callers never branch on the shape.
//!
//! Layout, in both shapes, relative to the archive root:
//!
//! | entry                                               | contents                             |
//! |-----------------------------------------------------|--------------------------------------|
//! | `default/manifest`                                  | `java.util.Properties` key/values    |
//! | `default/linkdata/module`                            | module header protobuf               |
//! | `default/linkdata/package_<fqname>/<NN>_<seg>.knm`   | per-package declaration fragments    |
//! | `default/linkdata/root_package/<NN>_.knm`            | the root package's own fragments     |
//! | `default/ir/*.kn[bdft]`                              | serialized Kotlin IR (bodies)        |
//! | `default/ir_inlinable_functions/*.kn[bdft]`          | prepared inline-function IR copies   |
//!
//! Declarations live in the `.knm` fragments, which carry the same Kotlin metadata protobuf the JVM
//! `@Metadata` reader already decodes — that decoder is what turns a fragment into declarations.
//! Bodies live under `default/ir/` in a separate, lower serialization; this module exposes those
//! entries as bytes and stops there.

mod annotation_ir;
pub mod archive_host;
pub mod backend;
mod body_encoding;
mod body_tree;
mod class_ir;
pub(crate) mod dependency_inline_bodies;
mod enum_special_members;
mod inline_ir;
mod ir_tables;
mod physical_signatures;
mod prepared_inline;
mod property_ir;
pub mod write;
mod zip_container;

use std::collections::BTreeMap;
use std::fmt;

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use krusty_core::file_digests::{ReadWitness, RememberedDigests};

/// A klib's root directory tree, below which every entry path in this module is relative.
const ARCHIVE_COMPONENT: &str = "default";
/// A named package's fragments live under this, followed by the package's fully qualified name.
const PACKAGE_PREFIX: &str = "default/linkdata/package_";
/// The ROOT package's fragments live under their own directory instead — `package_` with an empty
/// name is not what the serializer writes. Every klib in the reference distribution has one.
const ROOT_PACKAGE_PREFIX: &str = "default/linkdata/root_package/";
/// Serialized Kotlin IR — the bodies. Read as opaque bytes here.
const IR_PREFIX: &str = "default/ir/";
/// Kotlin 2.4's separate, standard component for prepared inline-function copies.
const INLINABLE_IR_PREFIX: &str = "default/ir_inlinable_functions/";
/// Guard against a symlink cycle in an unpacked klib. A klib's own tree is three levels deep.
const MAX_DIRECTORY_DEPTH: usize = 8;

/// The entry of krusty's replacement for a Kotlin/Native platform library that lists, one per
/// line as Kotlin/Native's `klib dump-metadata-signatures` renders them, the signatures only the
/// replaced library declares. It words declines, so it is a semantic channel.
pub const STOCK_ONLY_SIGNATURES_ENTRY: &str = "default/stock_only_signatures";

fn semantic_entry(entry: &str) -> bool {
    entry == "default/manifest"
        || entry == STOCK_ONLY_SIGNATURES_ENTRY
        || entry.starts_with("default/linkdata/")
        || entry.starts_with("default/ir/")
        || entry.starts_with("default/ir_inlinable_functions/")
}

fn native_import_entry(entry: &str) -> bool {
    entry.starts_with("default/targets/") && entry.ends_with("/imports")
}

/// One `.knm` metadata fragment, resolved to the package it declares into.
///
/// A package's declarations are split across numbered fragments by the serializer, so several
/// fragments share one `package_fqname` and must all be decoded to see the whole package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlibFragment {
    /// The package's fully qualified Kotlin name; empty for the root package.
    pub package_fqname: String,
    /// The archive-relative entry path, to hand back to [`KlibArchive::read`].
    pub entry: String,
}

/// A klib, opened from either on-disk shape.
pub struct KlibArchive {
    root: PathBuf,
    source: Source,
    /// File entries, archive-relative with `/` separators, sorted. Directory entries are dropped:
    /// a zip klib records them and an unpacked one does not, and no caller distinguishes a library
    /// by which shape it came from.
    entries: Vec<String>,
    /// Immutable bytes of every selected channel this compiler consumes: declarations and bodies,
    /// plus Native import facts when Native input assembly opened it. The fingerprint and every
    /// decoder read this same snapshot, so replacing a KLIB in place cannot authenticate one
    /// generation while publishing declarations or link facts from another.
    ///
    /// An unpacked KLIB has no record of its contents to check a later read against, so its
    /// channels are read when it is opened. A zip KLIB's channels are read on first use instead:
    /// every read goes through the archive handle opened with the central directory, and each
    /// entry's CRC-32 is checked against that directory, so a later read yields the opened
    /// generation's bytes or fails. A caller that consults a few packages of a large library then
    /// inflates only those entries.
    semantic_entries: BTreeMap<String, SemanticEntry>,
    /// The identity of this instance's content, see `content_fingerprint`. A zip's is taken when
    /// it is opened; an unpacked KLIB's is kept once computed. Another instance of the same path,
    /// such as a reopen that checks the path is current, computes its own.
    fingerprint: OnceLock<[u8; 32]>,
    /// The digests of files read before, so an unchanged one is not hashed again.
    digests: &'static RememberedDigests,
    /// Native input assembly widens the selected snapshot with its target import facts. Other
    /// KLIB consumers do not let a Native-only entry perturb their semantic/body generation.
    native_imports_frozen: bool,
}

/// The uncompressed size of an entry: what a zip's central directory records, and what an
/// unpacked KLIB's file yields when it is frozen at open.
#[derive(Clone, Copy)]
pub(crate) struct EntryRecord {
    pub(crate) size: u64,
}

/// One selected channel: its record, and its bytes once they are read.
struct SemanticEntry {
    record: OnceLock<EntryRecord>,
    bytes: OnceLock<Arc<[u8]>>,
    /// What an unpacked KLIB's read of this entry's file proved about `bytes`.
    witness: OnceLock<ReadWitness>,
}

enum Source {
    /// `zip::ZipArchive` reads through `&mut self`, so a shared archive needs the lock. It reads
    /// the bytes the archive was digested from, kept for as long as the archive is open.
    MemoryZip(Mutex<crate::archive::MemoryArchive>),
    Directory {
        canonical_root: PathBuf,
    },
}

/// A structural or I/O failure while opening or reading a KLIB container.
///
/// Container failures are never translated into an empty library. A dependency selected by the
/// compiler is either a readable KLIB or an explicit error; otherwise corruption would surface much
/// later as an unrelated unresolved-reference diagnostic.
#[derive(Debug)]
pub enum KlibError {
    Io {
        operation: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    InvalidZip {
        path: PathBuf,
        detail: String,
    },
    MissingDefaultTree {
        path: PathBuf,
    },
    InvalidEntryPath {
        archive: PathBuf,
        entry: String,
    },
    DuplicateEntry {
        archive: PathBuf,
        entry: String,
    },
    SymlinkEntry {
        archive: PathBuf,
        path: PathBuf,
    },
    UnsupportedEntry {
        archive: PathBuf,
        path: PathBuf,
    },
    NonUtf8Entry {
        archive: PathBuf,
        path: PathBuf,
    },
    DirectoryDepth {
        archive: PathBuf,
        path: PathBuf,
        maximum: usize,
    },
    MissingEntry {
        archive: PathBuf,
        entry: String,
    },
    PoisonedArchive {
        path: PathBuf,
    },
    PoisonedCache {
        path: PathBuf,
    },
    InvalidManifest {
        path: PathBuf,
        source: KlibManifestError,
    },
}

impl fmt::Display for KlibError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                operation,
                path,
                source,
            } => write!(formatter, "cannot {operation} {}: {source}", path.display()),
            Self::InvalidZip { path, detail } => {
                write!(formatter, "invalid KLIB zip {}: {detail}", path.display())
            }
            Self::MissingDefaultTree { path } => {
                write!(formatter, "KLIB {} has no default/ tree", path.display())
            }
            Self::InvalidEntryPath { archive, entry } => write!(
                formatter,
                "KLIB {} contains unsafe entry path {entry:?}",
                archive.display()
            ),
            Self::DuplicateEntry { archive, entry } => write!(
                formatter,
                "KLIB {} contains duplicate entry {entry:?}",
                archive.display()
            ),
            Self::SymlinkEntry { archive, path } => write!(
                formatter,
                "KLIB {} contains symlink {}",
                archive.display(),
                path.display()
            ),
            Self::UnsupportedEntry { archive, path } => write!(
                formatter,
                "KLIB {} contains unsupported entry {}",
                archive.display(),
                path.display()
            ),
            Self::NonUtf8Entry { archive, path } => write!(
                formatter,
                "KLIB {} contains a non-UTF-8 entry name at {}",
                archive.display(),
                path.display()
            ),
            Self::DirectoryDepth {
                archive,
                path,
                maximum,
            } => write!(
                formatter,
                "KLIB {} exceeds directory depth {maximum} at {}",
                archive.display(),
                path.display()
            ),
            Self::MissingEntry { archive, entry } => write!(
                formatter,
                "KLIB {} has no entry {entry:?}",
                archive.display()
            ),
            Self::PoisonedArchive { path } => {
                write!(
                    formatter,
                    "KLIB archive lock is poisoned for {}",
                    path.display()
                )
            }
            Self::PoisonedCache { path } => {
                write!(
                    formatter,
                    "KLIB cache lock is poisoned for {}",
                    path.display()
                )
            }
            Self::InvalidManifest { path, source } => {
                write!(
                    formatter,
                    "invalid KLIB manifest {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for KlibError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::InvalidManifest { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A malformed `java.util.Properties` document in `default/manifest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KlibManifestError {
    InvalidUtf8 { valid_up_to: usize },
    InvalidUnicodeEscape { escape: String },
}

impl fmt::Display for KlibManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 { valid_up_to } => {
                write!(formatter, "invalid UTF-8 at byte {valid_up_to}")
            }
            Self::InvalidUnicodeEscape { escape } => {
                write!(formatter, "invalid Unicode escape {escape:?}")
            }
        }
    }
}

impl std::error::Error for KlibManifestError {}

impl KlibArchive {
    /// Open `path` as a klib, accepting either a zip file or an unpacked directory.
    ///
    pub fn open(path: &Path) -> Result<Self, KlibError> {
        Self::open_snapshot(path, false)
    }

    pub(crate) fn open_bytes(
        path: &Path,
        bytes: Arc<[u8]>,
        native_imports_frozen: bool,
    ) -> Result<Self, KlibError> {
        let fingerprint = archive_host::archive_host().sha256(&bytes);
        Self::open_digested(
            path,
            bytes,
            fingerprint,
            RememberedDigests::process(),
            native_imports_frozen,
        )
    }

    /// [`Self::open_bytes`] with the SHA-256 of `bytes` already known.
    fn open_digested(
        path: &Path,
        bytes: Arc<[u8]>,
        fingerprint: [u8; 32],
        digests: &'static RememberedDigests,
        native_imports_frozen: bool,
    ) -> Result<Self, KlibError> {
        let mut reader = Cursor::new(bytes.clone());
        let directory = zip_container::census(path, &mut reader, bytes.len() as u64)?;
        let mut archive = crate::archive::open_shared_bytes(bytes)
            .map_err(|error| zip_container::invalid_zip(path, error.to_string()))?;
        let (entries, records) = zip_container::zip_entries(path, &mut archive, directory)?;
        let mut archive = Self {
            root: path.to_path_buf(),
            source: Source::MemoryZip(Mutex::new(archive)),
            entries,
            semantic_entries: BTreeMap::new(),
            fingerprint: OnceLock::from(fingerprint),
            digests,
            native_imports_frozen,
        };
        archive.select_semantic_entries(&records);
        Ok(archive)
    }

    /// Open a Native compiler input, freezing its import facts beside semantic/body channels.
    pub(crate) fn open_with_native_imports(path: &Path) -> Result<Self, KlibError> {
        Self::open_snapshot(path, true)
    }

    fn open_snapshot(path: &Path, native_imports_frozen: bool) -> Result<Self, KlibError> {
        Self::open_snapshot_remembering(path, native_imports_frozen, RememberedDigests::process())
    }

    fn open_snapshot_remembering(
        path: &Path,
        native_imports_frozen: bool,
        digests: &'static RememberedDigests,
    ) -> Result<Self, KlibError> {
        let metadata = std::fs::symlink_metadata(path).map_err(|source| KlibError::Io {
            operation: "inspect",
            path: path.to_path_buf(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(KlibError::SymlinkEntry {
                archive: path.to_path_buf(),
                path: path.to_path_buf(),
            });
        }
        if metadata.is_dir() {
            if !path.join(ARCHIVE_COMPONENT).is_dir() {
                return Err(KlibError::MissingDefaultTree {
                    path: path.to_path_buf(),
                });
            }
            let canonical_root = std::fs::canonicalize(path).map_err(|source| KlibError::Io {
                operation: "canonicalize",
                path: path.to_path_buf(),
                source,
            })?;
            let mut entries = Vec::new();
            collect_directory_entries(path, path, String::new(), 0, &mut entries)?;
            entries.sort();
            reject_duplicate_entries(path, &entries)?;
            let mut archive = Self {
                root: path.to_path_buf(),
                source: Source::Directory { canonical_root },
                entries,
                semantic_entries: BTreeMap::new(),
                fingerprint: OnceLock::new(),
                digests,
                native_imports_frozen,
            };
            archive.select_semantic_entries(&BTreeMap::new());
            archive.freeze_semantic_entries()?;
            return Ok(archive);
        }
        if !metadata.is_file() {
            return Err(KlibError::UnsupportedEntry {
                archive: path.to_path_buf(),
                path: path.to_path_buf(),
            });
        }
        // One read of the file is both digested and parsed, so the identity names exactly the
        // generation this archive serves, however the path changes afterwards.
        let (bytes, witness) = digests.witness(path, || {
            read_shared_file(path).map_err(|source| KlibError::Io {
                operation: "read",
                path: path.to_path_buf(),
                source,
            })
        })?;
        let fingerprint = digests.digest(&witness).unwrap_or_else(|| {
            let fingerprint = archive_host::archive_host().sha256(&bytes);
            digests.remember(&witness, fingerprint);
            fingerprint
        });
        Self::open_digested(path, bytes, fingerprint, digests, native_imports_frozen)
    }

    /// Where this klib was opened from, for diagnostics.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Every file entry, archive-relative and sorted.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// The identity of this opened KLIB's content, for provider snapshots to tell an archive
    /// rebuilt in place from the one an earlier independently analyzed module selected.
    ///
    /// A zip KLIB is identified by the SHA-256 of its file's bytes, taken once when it is opened
    /// from the same bytes every later read goes through. It inflates nothing: the compressed
    /// bytes already determine every entry, so any change to any entry, its name or the container
    /// changes the digest.
    ///
    /// A file read before under the same stamp is not hashed again: its digest is remembered for
    /// the process, see [`krusty_core::file_digests`].
    ///
    /// An unpacked KLIB has no container to digest, so it is identified by the SHA-256 of one
    /// record per selected entry, in sorted name order, of the name, the length and the SHA-256 of
    /// the entry's bytes, which it reads when it is opened. Its identity is not comparable with a
    /// zip's: the same contents packed differently are different archives.
    pub(crate) fn content_fingerprint(&self) -> Result<[u8; 32], KlibError> {
        if let Some(fingerprint) = self.fingerprint.get() {
            return Ok(*fingerprint);
        }
        let mut names = Vec::new();
        let mut contents = Vec::new();
        let mut witnesses = Vec::new();
        for (entry, selected) in &self.semantic_entries {
            let bytes = selected
                .bytes
                .get()
                .ok_or_else(|| KlibError::MissingEntry {
                    archive: self.root.clone(),
                    entry: entry.clone(),
                })?;
            names.push(entry);
            contents.push(&bytes[..]);
            witnesses.push(selected.witness.get());
        }
        let known = witnesses
            .iter()
            .map(|witness| witness.and_then(|witness| self.digests.digest(witness)))
            .collect::<Vec<_>>();
        let unknown = contents
            .iter()
            .zip(&known)
            .filter(|(_, known)| known.is_none())
            .map(|(bytes, _)| *bytes)
            .collect::<Vec<_>>();
        let host = archive_host::archive_host();
        let mut hashed = host.sha256_many(&unknown).into_iter();
        let digests = known
            .into_iter()
            .zip(witnesses)
            .map(|(known, witness)| {
                known.unwrap_or_else(|| {
                    let digest = hashed.next().expect("one digest per unknown entry");
                    if let Some(witness) = witness {
                        self.digests.remember(witness, digest);
                    }
                    digest
                })
            })
            .collect::<Vec<_>>();
        let mut records = Vec::new();
        for ((name, bytes), digest) in names.iter().zip(&contents).zip(&digests) {
            records.extend((name.len() as u64).to_le_bytes());
            records.extend(name.as_bytes());
            records.extend((bytes.len() as u64).to_le_bytes());
            records.extend(digest);
        }
        let fingerprint = host.sha256(&records);
        Ok(*self.fingerprint.get_or_init(|| fingerprint))
    }

    /// The uncompressed bytes of the selected channels, which is what a decode of the archive
    /// scales with. It is the records' total, so it does not depend on which entries were read.
    pub(crate) fn semantic_bytes(&self) -> usize {
        self.semantic_entries
            .values()
            .filter_map(|selected| selected.record.get())
            .map(|record| record.size as usize)
            .sum()
    }

    /// The uncompressed bytes of the prepared-inline component, which is what keeping its trees
    /// scales with.
    pub(crate) fn inlinable_ir_bytes(&self) -> usize {
        self.semantic_entries
            .iter()
            .filter(|(entry, _)| entry.starts_with(INLINABLE_IR_PREFIX))
            .filter_map(|(_, selected)| selected.record.get())
            .map(|record| record.size as usize)
            .sum()
    }

    /// Reopen `path` with the same selected channels as this archive snapshot.
    pub(crate) fn reopen_selected(&self, path: &Path) -> Result<Self, KlibError> {
        Self::open_snapshot(path, self.native_imports_frozen)
    }

    /// Read one entry's bytes. Missing or unreadable entries are corruption, never an empty symbol
    /// source.
    pub fn read(&self, entry: &str) -> Result<Vec<u8>, KlibError> {
        Ok(self.read_shared(entry)?.to_vec())
    }

    /// [`Self::read`] without a copy: a selected entry is inflated on its first read and every
    /// later read shares those bytes.
    pub fn read_shared(&self, entry: &str) -> Result<Arc<[u8]>, KlibError> {
        validate_entry_path(&self.root, entry)?;
        if self
            .entries
            .binary_search_by(|known| known.as_str().cmp(entry))
            .is_err()
        {
            return Err(KlibError::MissingEntry {
                archive: self.root.clone(),
                entry: entry.to_string(),
            });
        }
        let Some(frozen) = self.semantic_entries.get(entry) else {
            return Ok(self.read_source(entry)?.into());
        };
        if let Some(bytes) = frozen.bytes.get() {
            return Ok(Arc::clone(bytes));
        }
        // Two readers may race to the first read; both read the same checked generation.
        let bytes = self.read_source(entry)?;
        Ok(Arc::clone(frozen.bytes.get_or_init(|| bytes.into())))
    }

    /// Record which entries belong to the selected channels, without reading them. `records` are
    /// a zip's directory records; an unpacked KLIB has none, and records them when it is frozen.
    fn select_semantic_entries(&mut self, records: &BTreeMap<String, EntryRecord>) {
        self.semantic_entries = self
            .entries
            .iter()
            .filter(|entry| {
                semantic_entry(entry) || (self.native_imports_frozen && native_import_entry(entry))
            })
            .map(|entry| {
                let record = OnceLock::new();
                if let Some(known) = records.get(entry) {
                    let _ = record.set(*known);
                }
                (
                    entry.clone(),
                    SemanticEntry {
                        record,
                        bytes: OnceLock::new(),
                        witness: OnceLock::new(),
                    },
                )
            })
            .collect();
    }

    /// Read every selected channel now. An unpacked KLIB is frozen when it is opened, because no
    /// later read could prove it came from the opened generation.
    fn freeze_semantic_entries(&self) -> Result<(), KlibError> {
        for (entry, selected) in &self.semantic_entries {
            let (bytes, witness) = self
                .digests
                .witness(&self.root.join(entry), || self.read_source(entry))?;
            let _ = selected.witness.set(witness);
            let _ = selected.record.set(EntryRecord {
                size: bytes.len() as u64,
            });
            let _ = selected.bytes.set(bytes.into());
        }
        Ok(())
    }

    fn read_source(&self, entry: &str) -> Result<Vec<u8>, KlibError> {
        match &self.source {
            Source::MemoryZip(archive) => zip_container::read_zip_entry(&self.root, archive, entry),
            Source::Directory { canonical_root } => {
                let path = self.root.join(entry);
                reject_symlink_components(&self.root, &path)?;
                let canonical = std::fs::canonicalize(&path).map_err(|source| KlibError::Io {
                    operation: "canonicalize",
                    path: path.clone(),
                    source,
                })?;
                if !canonical.starts_with(canonical_root) {
                    return Err(KlibError::InvalidEntryPath {
                        archive: self.root.clone(),
                        entry: entry.to_string(),
                    });
                }
                std::fs::read(&canonical).map_err(|source| KlibError::Io {
                    operation: "read",
                    path: canonical,
                    source,
                })
            }
        }
    }

    /// The parsed `default/manifest`.
    pub fn manifest(&self) -> Result<KlibManifest, KlibError> {
        let bytes = self.read("default/manifest")?;
        KlibManifest::parse(&bytes).map_err(|source| KlibError::InvalidManifest {
            path: self.root.join("default/manifest"),
            source,
        })
    }

    /// The `default/linkdata/module` header protobuf, which names the packages the library declares.
    pub fn module_header(&self) -> Result<Vec<u8>, KlibError> {
        self.read("default/linkdata/module")
    }

    /// Every declaration fragment, ordered by package and then by the serializer's own chunk number.
    ///
    /// Chunk order is taken numerically rather than lexicographically so a library with more than a
    /// hundred fragments in one package does not sort `100_` before `11_`.
    pub fn package_fragments(&self) -> Vec<KlibFragment> {
        let mut fragments: Vec<(String, u32, String)> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.ends_with(".knm")
                    && (entry.starts_with(PACKAGE_PREFIX) || entry.starts_with(ROOT_PACKAGE_PREFIX))
            })
            .map(|entry| {
                let fqname = package_fqname(entry);
                (fqname, chunk_number(entry), entry.clone())
            })
            .collect();
        fragments.sort();
        fragments
            .into_iter()
            .map(|(package_fqname, _, entry)| KlibFragment {
                package_fqname,
                entry,
            })
            .collect()
    }

    /// The serialized-IR entries, as archive-relative paths. The bodies live here; decoding them is
    /// a separate, lower serialization this module deliberately does not enter.
    pub fn ir_entries(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|entry| entry.starts_with(IR_PREFIX) || entry.starts_with(INLINABLE_IR_PREFIX))
            .map(String::as_str)
            .collect()
    }

    /// Whether this library carries Kotlin 2.4's standard prepared-inline IR component.
    pub fn has_inlinable_ir(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.starts_with(INLINABLE_IR_PREFIX))
    }

    /// Whether this library carries its ordinary serialized-IR component.
    pub fn has_main_ir(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.starts_with(IR_PREFIX))
    }
}

/// A file's bytes read straight into the shared buffer the archive keeps, without a second copy.
fn read_shared_file(path: &Path) -> std::io::Result<Arc<[u8]>> {
    let mut file = std::fs::File::open(path)?;
    let length = usize::try_from(file.metadata()?.len())
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::FileTooLarge))?;
    let mut bytes: Arc<[u8]> = std::iter::repeat_n(0, length).collect();
    file.read_exact(Arc::get_mut(&mut bytes).expect("the buffer is not shared yet"))?;
    if file.read(&mut [0])? != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the file grew while it was read",
        ));
    }
    Ok(bytes)
}

/// The package a fragment declares into, from its entry path.
///
/// Three spellings the serializer writes are accepted. A named package lives in its own directory
/// (`default/linkdata/package_kotlin.collections/03_collections.knm`) or, in a library with one
/// fragment per package, as a single flat entry (`default/linkdata/package_kotlin.collections.knm`).
/// The ROOT package is `default/linkdata/root_package/0_.knm` — a directory of its own rather than
/// `package_` with nothing after it — and yields the empty name.
fn package_fqname(entry: &str) -> String {
    if entry.starts_with(ROOT_PACKAGE_PREFIX) {
        return String::new();
    }
    let rest = &entry[PACKAGE_PREFIX.len()..];
    match rest.split_once('/') {
        Some((fqname, _)) => fqname.to_string(),
        None => rest.trim_end_matches(".knm").to_string(),
    }
}

/// The serializer's chunk number from a fragment file name (`03_collections.knm` → 3).
///
/// A flat fragment has no number; it sorts last, behind every numbered chunk of its package.
fn chunk_number(entry: &str) -> u32 {
    let name = entry.rsplit('/').next().unwrap_or(entry);
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(u32::MAX)
}

fn validate_entry_path(archive: &Path, entry: &str) -> Result<(), KlibError> {
    let path = Path::new(entry);
    let portable_windows_prefix = entry
        .as_bytes()
        .get(..2)
        .is_some_and(|prefix| prefix[0].is_ascii_alphabetic() && prefix[1] == b':');
    let only_normal_components = path
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)));
    if entry.is_empty()
        || path.is_absolute()
        || portable_windows_prefix
        || entry.contains('\\')
        || !only_normal_components
        || entry
            .split('/')
            .any(|component| component.is_empty() || component == "." || component == "..")
    {
        return Err(KlibError::InvalidEntryPath {
            archive: archive.to_path_buf(),
            entry: entry.to_string(),
        });
    }
    Ok(())
}

fn reject_duplicate_entries(archive: &Path, entries: &[String]) -> Result<(), KlibError> {
    for pair in entries.windows(2) {
        if pair[0] == pair[1] {
            return Err(KlibError::DuplicateEntry {
                archive: archive.to_path_buf(),
                entry: pair[0].clone(),
            });
        }
    }
    Ok(())
}

fn collect_directory_entries(
    archive: &Path,
    root: &Path,
    prefix: String,
    depth: usize,
    out: &mut Vec<String>,
) -> Result<(), KlibError> {
    if depth > MAX_DIRECTORY_DEPTH {
        return Err(KlibError::DirectoryDepth {
            archive: archive.to_path_buf(),
            path: root.join(&prefix),
            maximum: MAX_DIRECTORY_DEPTH,
        });
    }
    let directory = std::fs::read_dir(root.join(&prefix)).map_err(|source| KlibError::Io {
        operation: "list",
        path: root.join(&prefix),
        source,
    })?;
    for child in directory {
        let child = child.map_err(|source| KlibError::Io {
            operation: "list",
            path: root.join(&prefix),
            source,
        })?;
        let child_path = child.path();
        let name = child
            .file_name()
            .into_string()
            .map_err(|_| KlibError::NonUtf8Entry {
                archive: archive.to_path_buf(),
                path: child_path.clone(),
            })?;
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        validate_entry_path(archive, &path)?;
        let kind = child.file_type().map_err(|source| KlibError::Io {
            operation: "inspect",
            path: child_path.clone(),
            source,
        })?;
        if kind.is_symlink() {
            return Err(KlibError::SymlinkEntry {
                archive: archive.to_path_buf(),
                path: child_path,
            });
        }
        if kind.is_dir() {
            collect_directory_entries(archive, root, path, depth + 1, out)?;
        } else if kind.is_file() {
            out.push(path);
        } else {
            return Err(KlibError::UnsupportedEntry {
                archive: archive.to_path_buf(),
                path: child_path,
            });
        }
    }
    Ok(())
}

fn reject_symlink_components(archive: &Path, path: &Path) -> Result<(), KlibError> {
    let relative = path
        .strip_prefix(archive)
        .map_err(|_| KlibError::InvalidEntryPath {
            archive: archive.to_path_buf(),
            entry: path.display().to_string(),
        })?;
    let mut current = archive.to_path_buf();
    for component in relative.components() {
        current.push(component);
        let metadata = std::fs::symlink_metadata(&current).map_err(|source| KlibError::Io {
            operation: "inspect",
            path: current.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(KlibError::SymlinkEntry {
                archive: archive.to_path_buf(),
                path: current,
            });
        }
    }
    Ok(())
}

/// A klib's `default/manifest`: the library's identity, versions and target set.
///
/// The file is a `java.util.Properties` document. The distribution's own manifests happen to be plain
/// `key=value` lines, but that is a property of those files and not of the format, so the separators,
/// escapes and line continuations `Properties` defines are honoured rather than assumed absent — a
/// manifest written by anything else may use them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KlibManifest {
    values: BTreeMap<String, String>,
}

impl KlibManifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, KlibManifestError> {
        let text = std::str::from_utf8(bytes).map_err(|error| KlibManifestError::InvalidUtf8 {
            valid_up_to: error.valid_up_to(),
        })?;
        let mut values = BTreeMap::new();
        for logical in logical_lines(text) {
            let Some((key, value)) = split_property(&logical)? else {
                continue;
            };
            values.insert(key, value);
        }
        Ok(Self { values })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The library's module name — what a dependent records in its own `depends` and what an
    /// `IdSignature` resolves against.
    pub fn unique_name(&self) -> Option<&str> {
        self.get("unique_name")
    }

    /// The KLIB ABI version: which layout the container and its linkdata follow.
    pub fn abi_version(&self) -> Option<&str> {
        self.get("abi_version")
    }

    /// The Kotlin metadata protobuf version of the `.knm` fragments.
    pub fn metadata_version(&self) -> Option<&str> {
        self.get("metadata_version")
    }

    pub fn compiler_version(&self) -> Option<&str> {
        self.get("compiler_version")
    }

    /// Which set of builtins the library was compiled against (`JS`, `WASM`, `NATIVE`, `COMMON`).
    /// This is the field that tells a common klib apart from a platform one.
    pub fn builtins_platform(&self) -> Option<&str> {
        self.get("builtins_platform")
    }

    /// The `unique_name`s this library depends on, in manifest order.
    ///
    /// The distribution's klibs omit the key entirely, so an empty result means the manifest is
    /// silent about the library graph, not that the library stands alone.
    pub fn depends(&self) -> Vec<&str> {
        self.words("depends")
    }

    /// The C types this library forward-declares without defining, as dotted class names
    /// (`cnames.structs.__dirstream`): what it exports to its dependents and what it includes
    /// from its headers. Kotlin/Native synthesizes a class for each one.
    pub fn forward_declarations(&self) -> Vec<&str> {
        let mut names = self.words("exportForwardDeclarations");
        names.extend(self.words("includedForwardDeclarations"));
        names
    }

    /// The concrete targets this library was compiled for.
    ///
    /// Native records `native_targets`, wasm records `wasm_targets`, and JS records neither — a JS
    /// klib has exactly one target and does not name it. An empty result therefore means
    /// "unconstrained", not "no target".
    pub fn targets(&self) -> Vec<&str> {
        let native = self.words("native_targets");
        if native.is_empty() {
            self.words("wasm_targets")
        } else {
            native
        }
    }

    fn words(&self, key: &str) -> Vec<&str> {
        self.get(key)
            .map(|value| value.split_whitespace().collect())
            .unwrap_or_default()
    }
}

/// Join `Properties` continuation lines: a line whose trailing run of backslashes is odd continues
/// into the next, and the continuation's leading whitespace is dropped.
fn logical_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending: Option<String> = None;
    for raw in text.lines() {
        let line = match &pending {
            Some(_) => raw.trim_start(),
            None => {
                let trimmed = raw.trim_start();
                if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                    continue;
                }
                trimmed
            }
        };
        let continues = trailing_backslashes(line) % 2 == 1;
        let body = if continues {
            &line[..line.len() - 1]
        } else {
            line
        };
        let mut accumulated = pending.take().unwrap_or_default();
        accumulated.push_str(body);
        if continues {
            pending = Some(accumulated);
        } else {
            lines.push(accumulated);
        }
    }
    if let Some(accumulated) = pending {
        lines.push(accumulated);
    }
    lines
}

fn trailing_backslashes(line: &str) -> usize {
    line.chars().rev().take_while(|c| *c == '\\').count()
}

/// Split one logical line at its first UNESCAPED `=`, `:` or run of whitespace, then unescape both
/// halves. `Properties` allows all three separators, which is why a key cannot simply be the text
/// before the first `=`.
fn split_property(line: &str) -> Result<Option<(String, String)>, KlibManifestError> {
    let mut key = String::new();
    let mut characters = line.chars().peekable();
    let mut separator_seen = false;
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                key.push('\\');
                if let Some(escaped) = characters.next() {
                    key.push(escaped);
                }
            }
            '=' | ':' => {
                separator_seen = true;
                break;
            }
            c if c.is_whitespace() => {
                // Whitespace ends the key; a single `=`/`:` may still follow it as the separator.
                while let Some(next) = characters.peek() {
                    if next.is_whitespace() {
                        characters.next();
                    } else {
                        break;
                    }
                }
                if matches!(characters.peek(), Some('=') | Some(':')) {
                    characters.next();
                }
                separator_seen = true;
                break;
            }
            c => key.push(c),
        }
    }
    if key.is_empty() {
        return Ok(None);
    }
    if !separator_seen {
        return Ok(Some((unescape(&key)?, String::new())));
    }
    let value: String = characters.collect();
    Ok(Some((unescape(&key)?, unescape(value.trim_start())?)))
}

fn unescape(text: &str) -> Result<String, KlibManifestError> {
    let mut out = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match characters.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let (high, high_escape) = unicode_code_unit(&mut characters)?;
                if (0xd800..=0xdbff).contains(&high) {
                    if characters.next() != Some('\\') || characters.next() != Some('u') {
                        return Err(KlibManifestError::InvalidUnicodeEscape {
                            escape: high_escape,
                        });
                    }
                    let (low, low_escape) = unicode_code_unit(&mut characters)?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(KlibManifestError::InvalidUnicodeEscape {
                            escape: format!("{high_escape}{low_escape}"),
                        });
                    }
                    let scalar =
                        0x10000 + ((u32::from(high) - 0xd800) << 10) + (u32::from(low) - 0xdc00);
                    out.push(char::from_u32(scalar).expect("validated surrogate pair"));
                } else if (0xdc00..=0xdfff).contains(&high) {
                    return Err(KlibManifestError::InvalidUnicodeEscape {
                        escape: high_escape,
                    });
                } else {
                    out.push(char::from_u32(u32::from(high)).expect("non-surrogate code unit"));
                }
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    Ok(out)
}

fn unicode_code_unit<I>(characters: &mut I) -> Result<(u16, String), KlibManifestError>
where
    I: Iterator<Item = char>,
{
    let mut digits = String::with_capacity(4);
    for _ in 0..4 {
        match characters.next() {
            Some(digit) if digit.is_ascii_hexdigit() => digits.push(digit),
            _ => {
                return Err(KlibManifestError::InvalidUnicodeEscape {
                    escape: format!("\\u{digits}"),
                });
            }
        }
    }
    let escape = format!("\\u{digits}");
    let value =
        u16::from_str_radix(&digits, 16).expect("four ASCII hexadecimal digits always fit in u16");
    Ok((value, escape))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let directory =
            std::env::temp_dir().join(format!("krusty-{tag}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create test directory");
        directory
    }

    fn write(root: &Path, entry: &str, contents: &[u8]) {
        let path = root.join(entry);
        std::fs::create_dir_all(path.parent().expect("entry has a parent"))
            .expect("create entry directory");
        std::fs::write(path, contents).expect("write entry");
    }

    // Raw stored ZIPs owned by this repository. They are intentionally not produced with
    // `zip::ZipWriter` in the test: the reader is exercised against fixed central-directory bytes,
    // including shapes a conforming writer refuses to create or silently normalizes.
    const VALID_ZIP: &str = "504b0304140000000000000021004395ff6914000000140000001000000064656661756c742f6d616e6966657374756e697175655f6e616d653d666978747572650a504b030414000000000000002100191e210c19000000190000001700000064656661756c742f6c696e6b646174612f6d6f64756c650a153c756e7061636b65644578616d706c654b6c69623e3a00504b030414000000000000002100d5e7263a51000000510000002400000064656661756c742f6c696e6b646174612f726f6f745f7061636b6167652f305f2e6b6e6d0a1d0a046d61696e0a066b6f746c696e0a04556e69740a076d61696e2e6b74120c0a0210010a060800100218001a1c1a0710003800e00a03f201040a023001d80affffffffffffffffff01e00a00ea0a00504b01021403140000000000000021004395ff691400000014000000100000000000000000000000a4810000000064656661756c742f6d616e6966657374504b0102140314000000000000002100191e210c1900000019000000170000000000000000000000a4814200000064656661756c742f6c696e6b646174612f6d6f64756c65504b0102140314000000000000002100d5e7263a5100000051000000240000000000000000000000a4819000000064656661756c742f6c696e6b646174612f726f6f745f7061636b6167652f305f2e6b6e6d504b05060000000003000300d5000000230100000000";
    const UNSAFE_PATH_ZIP: &str = "504b03041400000000008e69335d8316dc8c0100000001000000090000002e2e2f65736361706578504b03041400000000008e69335d5ff15c150e0000000e0000001000000064656661756c742f6d616e6966657374756e697175655f6e616d653d780a504b010214031400000000008e69335d8316dc8c01000000010000000900000000000000000000008001000000002e2e2f657363617065504b010214031400000000008e69335d5ff15c150e0000000e00000010000000000000000000000080012800000064656661756c742f6d616e6966657374504b0506000000000200020075000000640000000000";
    const DUPLICATE_ENTRY_ZIP: &str = "504b03041400000000008e69335d43beb7e801000000010000001000000064656661756c742f6d616e696665737461504b03041400000000008e69335df9efbe7101000000010000001000000064656661756c742f6d616e696665737462504b010214031400000000008e69335d43beb7e8010000000100000010000000000000000000000080010000000064656661756c742f6d616e6966657374504b010214031400000000008e69335df9efbe71010000000100000010000000000000000000000080012f00000064656661756c742f6d616e6966657374504b050600000000020002007c0000005e0000000000";
    const CORRUPT_CRC_ZIP: &str = "504b03041400000000008e69335d4395ff6914000000140000001000000064656661756c742f6d616e6966657374746e697175655f6e616d653d666978747572650a504b010214031400000000008e69335d4395ff69140000001400000010000000000000000000000080010000000064656661756c742f6d616e6966657374504b050600000000010001003e000000420000000000";
    const CORRUPT_CENTRAL_DIRECTORY_ZIP: &str = "504b03041400000000008e69335d4395ff6914000000140000001000000064656661756c742f6d616e6966657374756e697175655f6e616d653d666978747572650a504b03041400000000008e69335d61a807fe02000000020000001700000064656661756c742f6c696e6b646174612f6d6f64756c650801504b010214031400000000008e69335d4395ff69140000001400000010000000000000000000000080010000000064656661756c742f6d616e6966657374504b010214031400000000008e69335d61a807fe020000000200000017000000000000000000000080014200000064656661756c742f6c696e6b646174612f6d6f64756c6542414421000000000200020083000000790000000000";

    fn raw_zip(hex: &str) -> Vec<u8> {
        assert_eq!(hex.len() % 2, 0);
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let digit = |byte: u8| match byte {
                    b'0'..=b'9' => byte - b'0',
                    b'a'..=b'f' => byte - b'a' + 10,
                    _ => panic!("non-hex raw ZIP fixture byte"),
                };
                digit(pair[0]) << 4 | digit(pair[1])
            })
            .collect()
    }

    fn write_raw_zip(root: &Path, name: &str, bytes: &str) -> PathBuf {
        let path = root.join(name);
        std::fs::write(&path, raw_zip(bytes)).expect("write raw ZIP fixture");
        path
    }

    fn write_raw_zip_bytes(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = root.join(name);
        std::fs::write(&path, bytes).expect("write raw ZIP fixture");
        path
    }

    fn write_stored_zip(root: &Path, name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = root.join(name);
        let file = std::fs::File::create(&path).expect("create ZIP fixture");
        let mut archive = zip::ZipWriter::new(file);
        for (entry, contents) in entries {
            archive
                .start_file(
                    *entry,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .expect("start ZIP fixture entry");
            archive
                .write_all(contents)
                .expect("write ZIP fixture entry");
        }
        archive.finish().expect("finish ZIP fixture");
        path
    }

    #[test]
    fn manifest_reads_properties_separators_and_escapes() {
        let manifest = KlibManifest::parse(
            "# a comment\n\
             ! another\n\
             unique_name=mód\n\
             abi_version:2.4.0\n\
             metadata_version 2.4.0\n\
             depends=kotlin \\\n  kotlinx\n\
             escaped\\=key=value\n\
             controls=tab\\tline\\ncarriage\\rform\\f\n\
             unicode=\\u004b\n"
                .as_bytes(),
        )
        .expect("valid manifest");
        // Kotlin 2.4.10's metadata compiler writes the non-ASCII module name as raw UTF-8
        // (`mód` = `6d c3 b3 64`), while the surrounding grammar retains Properties escapes.
        assert_eq!(manifest.unique_name(), Some("mód"));
        assert_eq!(manifest.abi_version(), Some("2.4.0"));
        assert_eq!(manifest.metadata_version(), Some("2.4.0"));
        assert_eq!(manifest.depends(), vec!["kotlin", "kotlinx"]);
        assert_eq!(manifest.get("escaped=key"), Some("value"));
        assert_eq!(
            manifest.get("controls"),
            Some("tab\tline\ncarriage\rform\u{c}")
        );
        assert_eq!(manifest.get("unicode"), Some("K"));
        assert_eq!(manifest.get("absent"), None);
    }

    #[test]
    fn manifest_rejects_invalid_utf8_and_unicode_escapes_exactly() {
        assert_eq!(
            KlibManifest::parse(b"unique_name=\xff\n").unwrap_err(),
            KlibManifestError::InvalidUtf8 { valid_up_to: 12 }
        );
        assert_eq!(
            KlibManifest::parse(b"unique_name=\\u12\n").unwrap_err(),
            KlibManifestError::InvalidUnicodeEscape {
                escape: "\\u12".to_string()
            }
        );
        assert_eq!(
            KlibManifest::parse(b"unique_name=\\uD83Dx\n").unwrap_err(),
            KlibManifestError::InvalidUnicodeEscape {
                escape: "\\uD83D".to_string()
            }
        );
        assert_eq!(
            KlibManifest::parse(b"unique_name=\\uDE03\n").unwrap_err(),
            KlibManifestError::InvalidUnicodeEscape {
                escape: "\\uDE03".to_string()
            }
        );
        let manifest =
            KlibManifest::parse(b"unique_name=\\uD83D\\uDE03\n").expect("valid surrogate pair");
        assert_eq!(manifest.unique_name(), Some("😃"));
    }

    #[test]
    fn absent_manifest_reports_no_fields() {
        let manifest = KlibManifest::default();
        assert!(manifest.is_empty());
        assert_eq!(manifest.unique_name(), None);
        assert!(manifest.depends().is_empty());
        assert!(manifest.targets().is_empty());
    }

    #[test]
    fn native_targets_win_over_wasm_targets() {
        let native = KlibManifest::parse(b"native_targets=linux_x64 macos_arm64\n")
            .expect("valid native manifest");
        assert_eq!(native.targets(), vec!["linux_x64", "macos_arm64"]);
        let wasm = KlibManifest::parse(b"wasm_targets=wasm-js\n").expect("valid Wasm manifest");
        assert_eq!(wasm.targets(), vec!["wasm-js"]);
    }

    /// An unpacked klib is what a Kotlin/Native distribution ships, so the directory shape is a
    /// first-class input rather than a convenience.
    #[test]
    fn unpacked_directory_klib_reads_like_a_zip_one() {
        let root = temp_dir("klib-directory");
        write(
            &root,
            "default/manifest",
            b"unique_name=stdlib\nbuiltins_platform=NATIVE\n",
        );
        write(&root, "default/linkdata/module", b"module-header");
        write(&root, "default/linkdata/root_package/00_.knm", b"root");
        write(
            &root,
            "default/linkdata/package_kotlin.collections/03_collections.knm",
            b"three",
        );
        write(
            &root,
            "default/linkdata/package_kotlin.collections/100_collections.knm",
            b"hundred",
        );
        write(
            &root,
            "default/linkdata/package_kotlin.collections/11_collections.knm",
            b"eleven",
        );
        write(&root, "default/ir/bodies.knb", b"bodies");

        let archive = KlibArchive::open(&root).expect("open unpacked klib");
        let manifest = archive.manifest().expect("read manifest");
        assert_eq!(manifest.unique_name(), Some("stdlib"));
        assert_eq!(manifest.builtins_platform(), Some("NATIVE"));
        assert_eq!(
            archive
                .module_header()
                .expect("read module header")
                .as_slice(),
            &b"module-header"[..]
        );
        assert_eq!(archive.ir_entries(), vec!["default/ir/bodies.knb"]);

        let fragments = archive.package_fragments();
        assert_eq!(
            fragments
                .iter()
                .map(|fragment| (fragment.package_fqname.as_str(), fragment.entry.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("", "default/linkdata/root_package/00_.knm"),
                (
                    "kotlin.collections",
                    "default/linkdata/package_kotlin.collections/03_collections.knm"
                ),
                (
                    "kotlin.collections",
                    "default/linkdata/package_kotlin.collections/11_collections.knm"
                ),
                (
                    "kotlin.collections",
                    "default/linkdata/package_kotlin.collections/100_collections.knm"
                ),
            ],
            "fragments order by package, then by the serializer's chunk number"
        );
        assert_eq!(
            archive
                .read(&fragments[1].entry)
                .expect("read fragment")
                .as_slice(),
            &b"three"[..]
        );
        assert!(matches!(
            archive.read("default/ir/absent.knb"),
            Err(KlibError::MissingEntry { .. })
        ));
        assert!(matches!(
            archive.read("../outside"),
            Err(KlibError::InvalidEntryPath { .. })
        ));
    }

    #[test]
    fn opened_archive_reads_the_fingerprinted_semantic_snapshot() {
        let root = temp_dir("klib-semantic-snapshot");
        write(&root, "default/manifest", b"unique_name=fixture\n");
        write(&root, "default/linkdata/module", b"module-header");
        let archive = KlibArchive::open(&root).expect("open the initial KLIB generation");
        let initial = archive
            .content_fingerprint()
            .expect("fingerprint the opened generation");

        write(&root, "default/linkdata/module", b"replacement-header");
        write(&root, "default/ir/new-body.knb", b"new serialized body");

        assert_eq!(
            archive
                .content_fingerprint()
                .expect("fingerprint the frozen KLIB generation"),
            initial,
            "the provider identity and decoded bytes come from one immutable snapshot"
        );
        assert_eq!(
            archive
                .module_header()
                .expect("read the frozen module header"),
            b"module-header",
            "a replacement at the selected path cannot alter decoded snapshot bytes"
        );
        assert!(archive.ir_entries().is_empty());
        std::fs::remove_dir_all(root).expect("remove semantic-snapshot fixture");
    }

    #[test]
    fn repository_owned_zip_klib_reads_the_same_container_contract() {
        let root = temp_dir("klib-zip");
        let path = write_raw_zip(&root, "fixture.klib", VALID_ZIP);

        let archive = KlibArchive::open(&path).expect("open fixture KLIB");
        assert_eq!(
            archive.entries(),
            [
                "default/linkdata/module",
                "default/linkdata/root_package/0_.knm",
                "default/manifest"
            ]
        );
        let manifest = archive.manifest().expect("read fixture manifest");
        assert_eq!(manifest.unique_name(), Some("fixture"));
        assert_eq!(
            archive.module_header().expect("read fixture module"),
            raw_zip("0a153c756e7061636b65644578616d706c654b6c69623e3a00")
        );
        assert_eq!(archive.package_fragments().len(), 1);
        assert_eq!(archive.package_fragments()[0].package_fqname, "");
    }

    #[test]
    fn memory_klib_validates_and_freezes_the_same_zip_entries_as_a_file() {
        let root = temp_dir("klib-memory");
        let path = write_raw_zip(&root, "fixture.klib", VALID_ZIP);
        let file = KlibArchive::open(&path).expect("open fixture");
        let memory =
            KlibArchive::open_bytes(Path::new("memory.klib"), raw_zip(VALID_ZIP).into(), false)
                .expect("open memory KLIB");
        assert_eq!(memory.entries(), file.entries());
        assert_eq!(
            memory.content_fingerprint().expect("memory fingerprint"),
            file.content_fingerprint().expect("file fingerprint")
        );
        assert_eq!(
            memory.module_header().expect("memory header"),
            file.module_header().expect("file header")
        );
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn a_memory_klib_rejects_duplicate_zip_entries() {
        let path = Path::new("memory.klib");
        match KlibArchive::open_bytes(path, raw_zip(DUPLICATE_ENTRY_ZIP).into(), false) {
            Err(KlibError::DuplicateEntry { archive, entry }) => {
                assert_eq!(archive, path);
                assert_eq!(entry, "default/manifest");
            }
            Err(error) => panic!("unexpected duplicate-entry error: {error}"),
            Ok(_) => panic!("duplicate-entry memory ZIP opened"),
        }
    }

    #[test]
    fn zip_entries_read_on_first_use_belong_to_the_opened_generation() {
        let root = temp_dir("klib-zip-generations");
        let generation = |module: &[u8]| -> Vec<(&'static str, Vec<u8>)> {
            vec![
                ("default/manifest", b"unique_name=fixture\n".to_vec()),
                ("default/linkdata/module", module.to_vec()),
            ]
        };
        let write_generation = |name: &str, module: &[u8]| {
            let entries = generation(module);
            let borrowed = entries
                .iter()
                .map(|(entry, bytes)| (*entry, bytes.as_slice()))
                .collect::<Vec<_>>();
            write_stored_zip(&root, name, &borrowed)
        };

        // Replaced by a rename after open: the cached entry and the entry first read after the
        // replacement both come from the opened generation, and publication sees the change.
        let path = write_generation("replaced.klib", b"first");
        let first_fingerprint = KlibArchive::open(&path)
            .and_then(|first| first.content_fingerprint())
            .expect("fingerprint the first generation");
        let opened = KlibArchive::open(&path).expect("open the first generation");
        assert_eq!(
            opened.manifest().expect("read the manifest").unique_name(),
            Some("fixture")
        );
        let replacement = write_generation("replacement.klib", b"second");
        std::fs::rename(&replacement, &path).expect("replace the KLIB path");
        assert_eq!(
            opened
                .read("default/linkdata/module")
                .expect("first read after replacement"),
            b"first"
        );
        let opened_fingerprint = opened
            .content_fingerprint()
            .expect("fingerprint the opened");
        assert_eq!(opened_fingerprint, first_fingerprint);
        let current = opened.reopen_selected(&path).expect("open the replacement");
        assert_ne!(
            current
                .content_fingerprint()
                .expect("fingerprint the replacement"),
            opened_fingerprint
        );

        // Rewritten in place with the same layout: the archive reads the bytes it was digested
        // from, so an entry first read afterwards is still the opened generation's.
        let path = write_generation("rewritten.klib", b"first");
        let opened = KlibArchive::open(&path).expect("open before the rewrite");
        let digest = opened
            .content_fingerprint()
            .expect("fingerprint the opened");
        let rewritten = write_generation("rewritten-bytes.klib", b"fresh");
        std::fs::write(&path, std::fs::read(&rewritten).expect("read the rewrite"))
            .expect("rewrite the KLIB in place");
        assert_eq!(
            opened
                .read("default/linkdata/module")
                .expect("read after the in-place rewrite"),
            b"first"
        );
        assert_eq!(
            opened.content_fingerprint().expect("fingerprint again"),
            digest
        );
        assert_ne!(
            opened
                .reopen_selected(&path)
                .expect("open the rewrite")
                .content_fingerprint()
                .expect("fingerprint the rewrite"),
            digest
        );

        // The fingerprint reads no entry, so a corrupt one nothing read is reported by its first
        // read, every time, and never published as bytes.
        let corrupt = write_raw_zip(&root, "corrupt-unread.klib", CORRUPT_CRC_ZIP);
        let opened = KlibArchive::open(&corrupt).expect("the central directory is intact");
        opened
            .content_fingerprint()
            .expect("the directory's records identify the archive");
        for attempt in ["first", "second"] {
            match opened.read("default/manifest") {
                Err(KlibError::Io { source, .. }) => {
                    assert_eq!(source.to_string(), "Invalid checksum", "{attempt}");
                }
                Err(error) => panic!("unexpected {attempt} read error: {error}"),
                Ok(bytes) => panic!("{attempt} read accepted corrupt bytes {bytes:?}"),
            }
        }

        std::fs::remove_dir_all(root).expect("remove zip generation fixtures");
    }

    #[test]
    fn a_zip_klib_is_identified_by_the_sha256_of_its_file() {
        use sha2::{Digest as _, Sha256};

        let root = temp_dir("klib-digest-definition");
        let path = write_stored_zip(
            &root,
            "digest.klib",
            &[
                ("default/manifest", b"unique_name=fixture\n"),
                ("default/linkdata/module", b"first"),
            ],
        );
        let bytes = std::fs::read(&path).expect("read the KLIB file");
        let expected: [u8; 32] = Sha256::digest(&bytes).into();

        let opened = KlibArchive::open(&path).expect("open the KLIB");
        assert_eq!(opened.content_fingerprint().expect("fingerprint"), expected);
        let memory = KlibArchive::open_bytes(&path, bytes.into(), false).expect("open the bytes");
        assert_eq!(
            memory.content_fingerprint().expect("fingerprint the bytes"),
            expected
        );
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    /// A memo whose clock is past the timestamp step of the fixtures just written.
    fn settled_digests() -> &'static RememberedDigests {
        fn later() -> std::time::SystemTime {
            std::time::SystemTime::now() + std::time::Duration::from_secs(60)
        }
        Box::leak(Box::new(RememberedDigests::new(later)))
    }

    fn fingerprint_with(path: &Path, digests: &'static RememberedDigests) -> [u8; 32] {
        KlibArchive::open_snapshot_remembering(path, false, digests)
            .expect("open the KLIB")
            .content_fingerprint()
            .expect("fingerprint")
    }

    /// Keeps `digest` as the one of the file at `path` as it is now.
    fn plant(digests: &RememberedDigests, path: &Path, digest: [u8; 32]) {
        let (_, witness) = digests
            .witness(path, || std::fs::read(path))
            .expect("read the file");
        digests.remember(&witness, digest);
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_zip_klib_is_not_hashed_again() {
        let root = temp_dir("klib-digest-remembered");
        let path = write_stored_zip(&root, "digest.klib", &[("default/manifest", b"a=1\n")]);
        let digests = settled_digests();
        let original = fingerprint_with(&path, digests);

        plant(digests, &path, [7; 32]);
        assert_eq!(fingerprint_with(&path, digests), [7; 32]);

        write_stored_zip(&root, "digest.klib", &[("default/manifest", b"a=two\n")]);
        let rewritten = fingerprint_with(&path, digests);
        assert_ne!(rewritten, [7; 32]);
        assert_ne!(rewritten, original);
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_entry_of_an_unpacked_klib_is_not_hashed_again() {
        let root = temp_dir("klib-entry-digest-remembered");
        write(&root, "default/manifest", b"unique_name=fixture\n");
        write(&root, "default/linkdata/module", b"first");
        let digests = settled_digests();
        let original = fingerprint_with(&root, digests);
        assert_eq!(fingerprint_with(&root, digests), original);

        let module = root.join("default/linkdata/module");
        plant(digests, &module, [7; 32]);
        assert_ne!(fingerprint_with(&root, digests), original);

        write(&root, "default/linkdata/module", b"second");
        let rewritten = fingerprint_with(&root, digests);
        let unremembered = fingerprint_with(&root, settled_digests());
        assert_eq!(rewritten, unremembered);
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn a_change_the_directory_does_not_record_changes_the_zip_identity() {
        let root = temp_dir("klib-digest-payload");
        let path = write_stored_zip(
            &root,
            "digest.klib",
            &[("default/linkdata/module", b"first")],
        );
        let original = KlibArchive::open(&path)
            .expect("open")
            .content_fingerprint()
            .expect("fingerprint");

        // Flip one payload byte: the size, name and central directory stay as they were, and a
        // CRC-32 collision is not needed to tell the generations apart.
        let mut bytes = std::fs::read(&path).expect("read");
        let at = bytes
            .windows(5)
            .position(|window| window == b"first")
            .expect("the stored payload");
        bytes[at] = b'F';
        let changed = write_raw_zip_bytes(&root, "changed.klib", &bytes);
        assert_ne!(
            KlibArchive::open(&changed)
                .expect("open the changed KLIB")
                .content_fingerprint()
                .expect("fingerprint the changed KLIB"),
            original
        );
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn an_unpacked_klib_is_identified_by_its_entries_names_and_contents() {
        let root = temp_dir("klib-digest-unpacked");
        let write_all = |dir: &str, module: &[u8]| {
            let unpacked = root.join(dir);
            write(&unpacked, "default/manifest", b"unique_name=fixture\n");
            write(&unpacked, "default/linkdata/module", module);
            KlibArchive::open(&unpacked)
                .expect("open the unpacked KLIB")
                .content_fingerprint()
                .expect("fingerprint the unpacked KLIB")
        };
        let first = write_all("a", b"first");
        assert_eq!(write_all("b", b"first"), first);
        assert_ne!(write_all("c", b"second"), first);
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn an_opened_zip_klib_digests_its_file_once_at_open() {
        let root = temp_dir("klib-digest-once");
        let path = write_stored_zip(
            &root,
            "digest.klib",
            &[
                ("default/manifest", b"unique_name=fixture\n"),
                ("default/linkdata/module", b"first"),
            ],
        );
        let opened = KlibArchive::open(&path).expect("open the KLIB");
        let digest = *opened.fingerprint.get().expect("digested at open");
        assert_eq!(opened.content_fingerprint().expect("digest again"), digest);
        let reopened = opened.reopen_selected(&path).expect("reopen the KLIB");
        assert_eq!(
            reopened.content_fingerprint().expect("reopen digest"),
            digest
        );
        std::fs::remove_dir_all(root).expect("remove digest fixtures");
    }

    #[test]
    fn raw_zip_failures_preserve_the_exact_container_error() {
        let root = temp_dir("klib-raw-zip-errors");

        let unsafe_path = write_raw_zip(&root, "unsafe.klib", UNSAFE_PATH_ZIP);
        match KlibArchive::open(&unsafe_path) {
            Err(KlibError::InvalidEntryPath { archive, entry }) => {
                assert_eq!(archive, unsafe_path);
                assert_eq!(entry, "../escape");
            }
            Err(error) => panic!("unexpected unsafe-path error: {error}"),
            Ok(_) => panic!("unsafe raw ZIP opened"),
        }

        let duplicate = write_raw_zip(&root, "duplicate.klib", DUPLICATE_ENTRY_ZIP);
        match KlibArchive::open(&duplicate) {
            Err(KlibError::DuplicateEntry { archive, entry }) => {
                assert_eq!(archive, duplicate);
                assert_eq!(entry, "default/manifest");
            }
            Err(error) => panic!("unexpected duplicate-entry error: {error}"),
            Ok(_) => panic!("duplicate-entry raw ZIP opened"),
        }

        // A zip KLIB's entries are read on first use, each checked against the CRC-32 that the
        // central directory read at open records for it.
        let corrupt_crc = write_raw_zip(&root, "corrupt-crc.klib", CORRUPT_CRC_ZIP);
        let opened = KlibArchive::open(&corrupt_crc).expect("the central directory is intact");
        match opened.manifest() {
            Err(KlibError::Io {
                operation,
                path,
                source,
            }) => {
                assert_eq!(operation, "read");
                assert_eq!(path, corrupt_crc.join("default/manifest"));
                assert_eq!(source.kind(), std::io::ErrorKind::InvalidData);
                assert_eq!(source.to_string(), "Invalid checksum");
            }
            Err(error) => panic!("unexpected corrupt-CRC error: {error}"),
            Ok(_) => panic!("corrupt-CRC entry read"),
        }

        let corrupt_central =
            write_raw_zip(&root, "corrupt-central.klib", CORRUPT_CENTRAL_DIRECTORY_ZIP);
        match KlibArchive::open(&corrupt_central) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, corrupt_central);
                assert_eq!(detail, "invalid Zip archive: Could not find EOCD");
            }
            Err(error) => panic!("unexpected central-directory error: {error}"),
            Ok(_) => panic!("corrupt-central-directory raw ZIP opened"),
        }
    }

    #[test]
    fn eocd_count_bounds_and_truncation_are_authoritative() {
        let root = temp_dir("klib-eocd-errors");

        let payload_signature = write_stored_zip(
            &root,
            "zip64-signature-in-payload.klib",
            &[(
                "default/manifest",
                b"unique_name=payload-PK\x06\x07-signature\n",
            )],
        );
        KlibArchive::open(&payload_signature)
            .expect("a ZIP64 signature in entry data is not a ZIP64 locator");

        let mut zip64_locator = raw_zip(VALID_ZIP);
        let eocd = zip64_locator.len() - 22;
        let mut locator = [0u8; 20];
        locator[..4].copy_from_slice(&0x0706_4b50u32.to_le_bytes());
        zip64_locator.splice(eocd..eocd, locator);
        let zip64_locator = write_raw_zip_bytes(&root, "zip64-locator.klib", &zip64_locator);
        match KlibArchive::open(&zip64_locator) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, zip64_locator);
                assert_eq!(detail, "ZIP64 KLIB archives are unsupported");
            }
            Err(error) => panic!("unexpected ZIP64-locator error: {error}"),
            Ok(_) => panic!("ZIP64 locator was accepted"),
        }

        let mut zip64_sentinel = raw_zip(VALID_ZIP);
        let eocd = zip64_sentinel.len() - 22;
        zip64_sentinel[eocd + 8..eocd + 12].copy_from_slice(&u16::MAX.to_le_bytes().repeat(2));
        let zip64_sentinel = write_raw_zip_bytes(&root, "zip64-sentinel.klib", &zip64_sentinel);
        match KlibArchive::open(&zip64_sentinel) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, zip64_sentinel);
                assert_eq!(detail, "ZIP64 KLIB archives are unsupported");
            }
            Err(error) => panic!("unexpected ZIP64-sentinel error: {error}"),
            Ok(_) => panic!("ZIP64 sentinel was accepted"),
        }

        let mut wrong_count = raw_zip(VALID_ZIP);
        let eocd = wrong_count.len() - 22;
        wrong_count[eocd + 8..eocd + 12].copy_from_slice(&4u16.to_le_bytes().repeat(2));
        let wrong_count = write_raw_zip_bytes(&root, "wrong-count.klib", &wrong_count);
        match KlibArchive::open(&wrong_count) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, wrong_count);
                assert_eq!(detail, "invalid central-directory entry 3 signature");
            }
            Err(error) => panic!("unexpected wrong-count error: {error}"),
            Ok(_) => panic!("wrong-count ZIP opened"),
        }

        let mut out_of_bounds = raw_zip(VALID_ZIP);
        let eocd = out_of_bounds.len() - 22;
        let central = u32::from_le_bytes(
            out_of_bounds[eocd + 16..eocd + 20]
                .try_into()
                .expect("EOCD directory offset"),
        ) as usize;
        let third =
            central + (46 + "default/manifest".len()) + (46 + "default/linkdata/module".len());
        out_of_bounds[third + 28..third + 30].copy_from_slice(&u16::MAX.to_le_bytes());
        let out_of_bounds = write_raw_zip_bytes(&root, "out-of-bounds.klib", &out_of_bounds);
        match KlibArchive::open(&out_of_bounds) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, out_of_bounds);
                assert_eq!(detail, "central-directory entry 2 exceeds EOCD bounds");
            }
            Err(error) => panic!("unexpected out-of-bounds error: {error}"),
            Ok(_) => panic!("out-of-bounds ZIP opened"),
        }

        let mut truncated = raw_zip(VALID_ZIP);
        let eocd = truncated.len() - 22;
        truncated.remove(eocd - 1);
        let truncated = write_raw_zip_bytes(&root, "truncated-directory.klib", &truncated);
        match KlibArchive::open(&truncated) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, truncated);
                assert_eq!(detail, "central-directory range exceeds the archive");
            }
            Err(error) => panic!("unexpected truncated-directory error: {error}"),
            Ok(_) => panic!("truncated central-directory ZIP opened"),
        }
    }

    #[test]
    fn archive_entry_validation_rejects_portable_prefix_and_separator_forms() {
        let archive = Path::new("fixture.klib");
        for entry in [
            "C:/default/manifest",
            "C:default/manifest",
            r"\\server\share\default\manifest",
            r"default\manifest",
        ] {
            match validate_entry_path(archive, entry) {
                Err(KlibError::InvalidEntryPath {
                    archive: actual_archive,
                    entry: actual_entry,
                }) => {
                    assert_eq!(actual_archive, archive);
                    assert_eq!(actual_entry, entry);
                }
                Err(error) => panic!("unexpected entry error for {entry:?}: {error}"),
                Ok(()) => panic!("unsafe entry accepted: {entry:?}"),
            }
        }
    }

    #[test]
    fn a_directory_without_a_default_tree_is_not_a_klib() {
        let root = temp_dir("klib-not-a-klib");
        write(&root, "META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\n");
        assert!(matches!(
            KlibArchive::open(&root),
            Err(KlibError::MissingDefaultTree { .. })
        ));
    }

    #[test]
    fn missing_and_corrupt_containers_are_explicit_errors() {
        let root = temp_dir("klib-container-errors");
        let missing = root.join("missing.klib");
        match KlibArchive::open(&missing) {
            Err(KlibError::Io {
                operation,
                path,
                source,
            }) => {
                assert_eq!(operation, "inspect");
                assert_eq!(path, missing);
                assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
            }
            Err(error) => panic!("unexpected missing-container error: {error}"),
            Ok(_) => panic!("missing container opened"),
        }

        let corrupt = root.join("corrupt.klib");
        std::fs::write(&corrupt, b"this is not a zip").expect("write corrupt container");
        match KlibArchive::open(&corrupt) {
            Err(KlibError::InvalidZip { path, detail }) => {
                assert_eq!(path, corrupt);
                assert_eq!(detail, "invalid Zip archive: Could not find EOCD");
            }
            Err(error) => panic!("unexpected corrupt-container error: {error}"),
            Ok(_) => panic!("corrupt container opened"),
        }
    }

    #[test]
    fn missing_manifest_and_frozen_entry_do_not_become_empty_data() {
        let root = temp_dir("klib-entry-errors");
        write(&root, "default/linkdata/module", b"module");
        let archive = KlibArchive::open(&root).expect("open container without manifest");
        assert!(matches!(
            archive.manifest(),
            Err(KlibError::MissingEntry { ref entry, .. }) if entry == "default/manifest"
        ));

        let module = root.join("default/linkdata/module");
        std::fs::remove_file(&module).expect("remove inventoried entry");
        assert_eq!(
            archive.module_header().expect("read the opened snapshot"),
            b"module",
            "a selected semantic entry is immutable after the archive opens"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unpacked_container_rejects_symlinks_instead_of_escaping_its_root() {
        use std::os::unix::fs::symlink;

        let root = temp_dir("klib-symlink");
        let outside = temp_dir("klib-outside");
        write(&outside, "manifest", b"unique_name=outside\n");
        std::fs::create_dir_all(root.join("default")).expect("create default tree");
        let link = root.join("default/manifest");
        symlink(outside.join("manifest"), &link).expect("create archive symlink");

        match KlibArchive::open(&root) {
            Err(KlibError::SymlinkEntry { archive, path }) => {
                assert_eq!(archive, root);
                assert_eq!(path, link);
            }
            Err(error) => panic!("unexpected symlink error: {error}"),
            Ok(_) => panic!("container with a symlink opened"),
        }
    }

    /// The root package has its own directory name, which is NOT `package_` with an empty tail: every
    /// klib the reference distribution ships spells it `root_package`, and a reader that only knew the
    /// `package_` prefix skipped the root package's declarations entirely.
    #[test]
    fn the_root_package_has_its_own_directory() {
        assert_eq!(package_fqname("default/linkdata/root_package/0_.knm"), "");
        assert_eq!(chunk_number("default/linkdata/root_package/0_.knm"), 0);
    }

    #[test]
    fn a_flat_fragment_names_its_package_too() {
        assert_eq!(
            package_fqname("default/linkdata/package_kotlin.collections.knm"),
            "kotlin.collections"
        );
        assert_eq!(
            chunk_number("default/linkdata/package_kotlin.knm"),
            u32::MAX
        );
        assert_eq!(
            chunk_number("default/linkdata/package_kotlin/07_kotlin.knm"),
            7
        );
    }
}
