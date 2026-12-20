//! Inputs and declaration authority for one checker pass.
use super::*;

pub(super) enum CheckerDeclarationIndex<'a> {
    None,
    Streamed(&'a crate::fir::ResolvedModuleIndex),
    /// Use the finalized flags while the annotation pass still uses Pass-1 name lookup.
    AnnotationPublication(&'a crate::fir::ResolvedModuleIndex),
}

impl<'a> CheckerDeclarationIndex<'a> {
    pub(super) fn lookup_index(&self) -> Option<&'a crate::fir::ResolvedModuleIndex> {
        match self {
            Self::Streamed(index) => Some(index),
            Self::AnnotationPublication(_) | Self::None => None,
        }
    }

    pub(super) fn finalized_facts(&self) -> Option<&'a crate::fir::ResolvedModuleIndex> {
        match self {
            Self::Streamed(index) | Self::AnnotationPublication(index) => Some(index),
            Self::None => None,
        }
    }
}

pub(super) struct IndexedFileCheck<'a, S: CheckerSymbolEnvironment + ?Sized> {
    pub(super) file: &'a File,
    pub(super) file_index: u32,
    pub(super) source_files: Option<&'a [File]>,
    pub(super) syms: &'a mut S,
    pub(super) declarations: CheckerDeclarationIndex<'a>,
    pub(super) diags: &'a mut DiagSink,
    pub(super) captures: CaptureDiscovery<'a>,
    pub(super) selected_declarations: Option<&'a crate::fx_hash::HashSet<Span>>,
    pub(super) selected_body_declarations: Option<&'a crate::fx_hash::HashSet<Span>>,
    pub(super) active_declarations: Option<&'a crate::fir::ActiveSourceDeclarations>,
    pub(super) selected_stable_roots:
        Option<&'a crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
    pub(super) selected_stable_bodies:
        Option<&'a crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
    pub(super) selected_stable_default_containers:
        Option<&'a crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
    pub(super) metadata_classifiers: &'a [crate::fir::DeclarationId],
    pub(super) fragment: SourceFragmentMode,
    pub(super) streamed_cache: Option<&'a crate::fir::StreamedModuleProjectionCache>,
}
