//! Source-file identities a class's source map needs when it inlines another file of this module.
//!
//! Common IR keeps the callee's source identity and source name. A target obtains physical owners
//! from its realization tables; this module does not reconstruct one from a source spelling.

use std::sync::Arc;

use crate::fir::SourceFileId;

/// One compilation input, in source-id order: its simple name (`Lib.kt`).
#[derive(Clone, Debug)]
pub struct SourceFileDebug {
    pub name: Arc<str>,
    /// One past the last physical newline, matching the highest source line FIR records.
    pub line_count: u32,
}

/// The module's source files, addressable by [`SourceFileId`].
#[derive(Clone, Debug, Default)]
pub struct SourceDebug {
    files: Vec<SourceFileDebug>,
    current: Option<SourceFileId>,
}

impl SourceDebug {
    pub(crate) fn from_map(
        map: &crate::fir::SourceMap,
        current: SourceFileId,
        line_counts: &[u32],
    ) -> Self {
        assert_eq!(
            line_counts.len(),
            map.len(),
            "source debug line counts must remain parallel with source identities"
        );
        let files = (0..map.len())
            .map(|raw| {
                let id = SourceFileId::from_raw(raw as u32);
                let file = map
                    .get(id)
                    .expect("source ids are allocated densely from zero");
                SourceFileDebug {
                    name: Arc::clone(&file.path),
                    line_count: line_counts[raw],
                }
            })
            .collect();
        Self {
            files,
            current: Some(current),
        }
    }

    pub fn file(&self, source: SourceFileId) -> Option<&SourceFileDebug> {
        self.files.get(source.raw() as usize)
    }

    pub fn is_current(&self, source: SourceFileId) -> bool {
        self.current == Some(source)
    }

    pub fn current(&self) -> Option<SourceFileId> {
        self.current
    }

    /// The line count of the file this IR lowers, the floor of its source line count.
    pub fn current_line_count(&self) -> u32 {
        self.current
            .and_then(|current| self.file(current))
            .map_or(0, |file| file.line_count)
    }
}
