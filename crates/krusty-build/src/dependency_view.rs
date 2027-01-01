//! What a dependent compilation observes of a compiled class directory, and its fingerprint.
//!
//! A build tool that recompiles a module only when this fingerprint of a dependency's output
//! moves skips the dependents of a body-only edit, and still recompiles them for every change
//! they could observe. The fingerprint is conservative rather than minimal:
//!
//! * **A class whose bytecode reaches a dependent contributes all of its bytes.** That is a class
//!   declaring an `inline` function or accessor (the inliner splices its bodies into the call
//!   site, and their `$default` variants live beside them), an anonymous class and a synthetic
//!   class such as a SAM wrapper (an inline call regenerates them into the caller).
//! * **Every other class contributes its compiler-visible declaration model**, the
//!   [`ClassInfo`](krusty::jvm::classreader::ClassInfo) the class reader hands the frontend:
//!   signatures, `ConstantValue`s (folded into the consumer), annotations with their payloads, and
//!   the fully decoded `@kotlin.Metadata`, contracts included. It carries no method body and no
//!   source map of one, so a body edit leaves it unchanged. Private members are kept: changing one
//!   recompiles dependents for nothing, which costs time but never correctness. The model is
//!   digested by its [`Canonical`](krusty::canonical::Canonical) encoding, which is derived, so a
//!   field the class reader gains later joins the fingerprint without a change here.
//! * **Any other file contributes its bytes**, as does a class file the reader rejects.
//!
//! Unlike [`crate::abi`], which models a reduced ABI with no bodies at all, this view is complete
//! for krusty as the dependent's compiler, so a dependent may be keyed on it.

use std::path::{Path, PathBuf};

use krusty::canonical::Canonical;
use krusty::jvm::classreader::{parse_class, ClassInfo, ACC_SYNTHETIC};
use krusty::types::type_name;

use crate::digest::{digest_bytes, Digest, Hasher};

/// The fingerprint of every file under `root`, keyed by its `/`-separated path relative to `root`.
pub fn directory_fingerprint(root: &Path) -> std::io::Result<Digest> {
    let mut files = Vec::new();
    collect_files(root, String::new(), &mut files)?;
    files.sort();
    let views = in_parallel(&files, |(relative, path)| {
        std::fs::read(path).map(|bytes| file_view(relative, &bytes))
    })?;
    Ok(fingerprint_of(
        files.iter().map(|(relative, _)| relative.as_str()),
        views,
    ))
}

/// The fingerprint of every file in the archive at `path`, keyed by its entry name and read
/// through the same view as a file of [`directory_fingerprint`]'s, so a dependency that reaches
/// its dependents as a jar is keyed as it is from its class directory. A directory entry holds no
/// file and enters as nothing, as a directory does; the archive's own layout (entry order,
/// timestamps, compression) is no part of what the compilation reads and none of the fingerprint.
pub fn archive_fingerprint(path: &Path) -> std::io::Result<Digest> {
    archive_contents_fingerprint(&std::fs::read(path)?)
}

/// [`archive_fingerprint`] of an archive whose contents are `bytes`, already read.
///
/// The entries are viewed on one flat fan-out. A caller fingerprinting many archives flattens them
/// itself with [`archive_entry_count`], [`archive_entry_views`] and [`archive_fingerprint_of`]
/// rather than nesting this call inside its own workers.
pub fn archive_contents_fingerprint(bytes: &[u8]) -> std::io::Result<Digest> {
    let slices = archive_slices(archive_entry_count(bytes)?);
    let views = crate::parallel::map(&slices, crate::parallel::workers(), |slice| {
        archive_entry_views(bytes, slice.clone())
    })
    .into_iter()
    .collect::<std::io::Result<Vec<_>>>()?;
    Ok(archive_fingerprint_of(
        views.into_iter().flatten().collect(),
    ))
}

/// How many entries one task of a fan-out over an archive's entries views: enough to amortize
/// opening the archive, few enough to spread one large archive over every worker.
const ARCHIVE_SLICE: usize = 256;

/// The index ranges that cover `entries` entries, in tasks of [`ARCHIVE_SLICE`].
pub fn archive_slices(entries: usize) -> Vec<std::ops::Range<usize>> {
    (0..entries)
        .step_by(ARCHIVE_SLICE)
        .map(|start| start..(start + ARCHIVE_SLICE).min(entries))
        .collect()
}

/// One non-directory entry of an archive as the fingerprint reads it.
pub struct EntryView {
    name: String,
    view: &'static str,
    digest: Digest,
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error)
}

/// The number of entries, directories included, in the archive whose contents are `bytes`. An
/// archive the zip reader rejects is an [`InvalidData`](std::io::ErrorKind::InvalidData) error.
pub fn archive_entry_count(bytes: &[u8]) -> std::io::Result<usize> {
    Ok(krusty::archive::open_bytes(bytes).map_err(invalid)?.len())
}

/// The views of the non-directory entries at `range` of the archive whose contents are `bytes`.
pub fn archive_entry_views(
    bytes: &[u8],
    range: std::ops::Range<usize>,
) -> std::io::Result<Vec<EntryView>> {
    let mut archive = krusty::archive::open_bytes(bytes).map_err(invalid)?;
    let mut views = Vec::new();
    let mut content = Vec::new();
    for index in range {
        let mut entry = archive.by_index(index).map_err(invalid)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(invalid)?.into_owned();
        content.clear();
        std::io::Read::read_to_end(&mut entry, &mut content)?;
        let (view, digest) = file_view(&name, &content);
        views.push(EntryView { name, view, digest });
    }
    Ok(views)
}

/// The fingerprint of an archive from the views of all of its entries, in any order: the archive's
/// own layout (entry order, timestamps, compression) is no part of what the compilation reads.
pub fn archive_fingerprint_of(mut views: Vec<EntryView>) -> Digest {
    views.sort_by(|left, right| left.name.cmp(&right.name));
    let names = views
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    fingerprint_of(
        names.iter().copied(),
        views
            .iter()
            .map(|entry| (entry.view, entry.digest))
            .collect(),
    )
}

/// `view` of every item, in order. A generated client is tens of thousands of classes; each file's
/// view is independent.
fn in_parallel<T: Sync>(
    items: &[T],
    view: impl Fn(&T) -> std::io::Result<(&'static str, Digest)> + Sync,
) -> std::io::Result<Vec<(&'static str, Digest)>> {
    crate::parallel::map(items, crate::parallel::workers(), view)
        .into_iter()
        .collect()
}

/// The fingerprint of the files named `paths`, in that order, entering by `views`.
fn fingerprint_of<'a>(
    paths: impl ExactSizeIterator<Item = &'a str>,
    views: Vec<(&'static str, Digest)>,
) -> Digest {
    let mut hasher = Hasher::new();
    hasher.count("files", paths.len());
    for (relative, (view, digest)) in paths.zip(views) {
        hasher.text("path", relative);
        hasher.text("view", view);
        hasher.nested("digest", digest);
    }
    hasher.finish()
}

fn collect_files(
    directory: &Path,
    prefix: String,
    files: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type()?.is_dir() {
            collect_files(&entry.path(), relative, files)?;
        } else {
            files.push((relative, entry.path()));
        }
    }
    Ok(())
}

/// How one file enters the fingerprint: its declaration model or all of its bytes.
fn file_view(relative: &str, bytes: &[u8]) -> (&'static str, Digest) {
    if relative.ends_with(".class") {
        if let Ok(mut class) = parse_class(bytes) {
            if !bytecode_reaches_dependents(&class) {
                without_source_map(&mut class);
                let mut declarations = Vec::new();
                class.encode(&mut declarations);
                return ("declarations", digest_bytes(&declarations));
            }
        }
    }
    ("bytes", digest_bytes(bytes))
}

/// Removes the class's source map from its declaration model. kotlinc publishes a class's
/// `SourceDebugExtension`, the line map of the inline bodies spliced into its own methods, a second
/// time as the BINARY-retained `@kotlin.jvm.internal.SourceDebugExtension`, and the class reader
/// keeps it among the class's annotations. It describes method bodies, and an edit that only moves
/// lines changes it; only an inline call that copies the class's bytecode reads it back, and such a
/// class enters the fingerprint by all of its bytes.
fn without_source_map(class: &mut ClassInfo) {
    let source_map = type_name("kotlin/jvm/internal/SourceDebugExtension");
    class
        .annotations
        .retain(|annotation| annotation.annotation != source_map);
}

fn bytecode_reaches_dependents(class: &ClassInfo) -> bool {
    // Metadata whose members do not decode is digested as bytes, as a class that does not parse.
    let Ok(members) = class
        .meta
        .members
        .decode(&class.methods, &class.meta.type_parameter_scope)
    else {
        return true;
    };
    class.access & ACC_SYNTHETIC != 0
        || class
            .inner_class_self()
            .is_some_and(|entry| entry.name.is_none())
        || members
            .class_functions
            .iter()
            .chain(members.package_functions.iter())
            .any(|function| function.is_inline())
        || members
            .class_properties
            .iter()
            .chain(members.package_properties.iter())
            .any(|property| property.getter_inline || property.setter_inline)
}
