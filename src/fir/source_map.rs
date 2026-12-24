//! Persistent source identities and origins without retaining source text or syntax.

use std::sync::Arc;

use super::body::OriginStore;
use super::identities::{next_id, SourceFileId};
use super::layered_tables::Shared;
use crate::types::{type_name, TypeName};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceFile {
    pub path: Arc<str>,
    pub package: TypeName,
    /// `PrioritizedEnumEntries`: the synthetic `entries` property outranks a same-named companion
    /// member. On by default for this compiler's language level; a source directive can turn it off.
    pub prioritized_enum_entries: bool,
}

#[derive(Debug, Default)]
pub struct SourceMap {
    files: Shared<Vec<SourceFile>>,
    origins: OriginStore,
}

impl SourceMap {
    /// Identity is per SOURCE INPUT, not per path. Two inputs may legitimately carry the same file
    /// name — a multiplatform `B.kt` in a common module and again in a platform module — and giving
    /// them one id collapses two files into a single set of anchors, body-work items, and
    /// diagnostics. It also breaks the positional `SourceFileId::from_raw(file_index)` that the rest
    /// of the pipeline builds, because ids would stop matching input order.
    pub fn insert(&mut self, path: impl Into<String>) -> SourceFileId {
        let id = SourceFileId::from_raw(next_id(self.files.len(), "source files"));
        self.files.push(SourceFile {
            path: path.into().into(),
            package: TypeName::ROOT,
            prioritized_enum_entries: true,
        });
        id
    }

    pub fn set_prioritized_enum_entries(&mut self, id: SourceFileId, enabled: bool) {
        let file = self
            .files
            .get_mut(id.raw() as usize)
            .expect("enum-entries priority requires an interned source identity");
        file.prioritized_enum_entries = enabled;
    }

    pub fn get(&self, id: SourceFileId) -> Option<&SourceFile> {
        self.files.get(id.raw() as usize)
    }

    pub fn set_package(&mut self, id: SourceFileId, package: Option<&str>) {
        let file = self
            .files
            .get_mut(id.raw() as usize)
            .expect("a source package requires an interned source identity");
        file.package = package
            .filter(|package| !package.is_empty())
            .map(|package| type_name(&package.replace('.', "/")))
            .unwrap_or(TypeName::ROOT);
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Fix the origins recorded so far as the part every [`fork`](Self::fork) shares.
    pub fn freeze(&mut self) {
        self.origins.freeze();
    }

    /// The frozen module's sources with an origin store one source file records into alone.
    pub fn fork(&self) -> Self {
        Self {
            files: self.files.fork(),
            origins: self.origins.fork(),
        }
    }

    /// The origin store alone, for a checked file that outlives this map.
    pub fn into_origins(self) -> OriginStore {
        self.origins
    }

    pub fn origins(&self) -> &OriginStore {
        &self.origins
    }

    pub fn origins_mut(&mut self) -> &mut OriginStore {
        &mut self.origins
    }

    pub fn storage_payload_bytes(&self) -> usize {
        self.files
            .iter()
            .map(|file| std::mem::size_of::<SourceFile>() + file.path.len())
            .sum::<usize>()
            + self.origins.storage_payload_bytes()
    }

    pub(super) fn path_payload_bytes(&self) -> usize {
        self.files.iter().map(|file| file.path.len()).sum()
    }
}
