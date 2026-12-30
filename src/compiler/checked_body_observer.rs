//! A consumer of Pass 2 that sees each checked body before common lowering takes it, with the
//! module index and the declaration unit it was checked in. Lowering is unaffected: an observer
//! reads checked FIR, never changes it.

use crate::ast::File;
use crate::fir::{
    ActiveSourceDeclarations, BodyOwnerId, DeclarationId, FirBody, ResolvedModuleIndex,
    SourceFileId, SourceMap,
};
use crate::resolve::PassTwoSymbols;

/// The module Pass 2 is about to check: its finalized index and its Kotlin sources, in input order.
pub(crate) struct ObservedModule<'a> {
    pub index: &'a ResolvedModuleIndex,
    pub source_map: &'a SourceMap,
    pub sources: &'a [ObservedSource<'a>],
}

pub(crate) struct ObservedSource<'a> {
    pub id: SourceFileId,
    pub text: &'a str,
}

/// One live parser declaration unit before its bodies are checked.
pub(crate) struct ObservedDeclarationUnit<'a> {
    pub index: &'a ResolvedModuleIndex,
    pub symbols: &'a PassTwoSymbols,
    pub file: &'a File,
    pub declarations: &'a ActiveSourceDeclarations,
    pub source: SourceFileId,
}

/// One checked body, with what it was checked against.
pub(crate) struct ObservedBody<'a> {
    pub index: &'a ResolvedModuleIndex,
    pub symbols: &'a PassTwoSymbols,
    pub source_map: &'a SourceMap,
    pub file: &'a File,
    pub declarations: &'a ActiveSourceDeclarations,
    pub source: SourceFileId,
    pub owner: BodyOwnerId,
    pub body: &'a FirBody,
}

impl ObservedDeclarationUnit<'_> {
    /// Whether `declaration`, a function or a primary constructor, is one of this unit's.
    fn declares(&self, declaration: DeclarationId) -> bool {
        self.declarations.function(self.file, declaration).is_some()
            || self
                .declarations
                .constructor(self.file, declaration)
                .is_some()
    }
}

/// Shows `observer` the checked parameter defaults of the declarations in `unit`. Pass 1 checks
/// them as part of their signatures, so Pass 2 checks no body for them.
pub(crate) fn observe_retained_defaults(
    observer: &mut dyn CheckedBodyObserver,
    unit: ObservedDeclarationUnit<'_>,
    symbols: &PassTwoSymbols,
    source_map: &SourceMap,
    defaults: &[FirBody],
) {
    for body in defaults {
        if !unit.declares(DeclarationId::from_raw(body.owner().raw())) {
            continue;
        }
        observer.observe(ObservedBody {
            index: unit.index,
            symbols,
            source_map,
            file: unit.file,
            declarations: unit.declarations,
            source: unit.source,
            owner: body.owner(),
            body,
        });
    }
}

pub(crate) trait CheckedBodyObserver {
    fn begin_module(&mut self, module: ObservedModule<'_>);

    fn observe_declaration_unit(&mut self, _unit: ObservedDeclarationUnit<'_>) {}

    fn observe(&mut self, body: ObservedBody<'_>);
}

/// Observes nothing: an ordinary compilation.
pub(crate) struct NoObserver;

impl CheckedBodyObserver for NoObserver {
    fn begin_module(&mut self, _module: ObservedModule<'_>) {}

    fn observe(&mut self, _body: ObservedBody<'_>) {}
}
