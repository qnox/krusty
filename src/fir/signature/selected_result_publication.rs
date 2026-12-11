//! Declaration-publication handoff for one callable already selected by signature semantics.

use super::{
    DiagnosticId, OriginId, ResolvedTy, ResolvedTypeAbbreviation, ResolvedTypeAbbreviations,
    SignatureScope,
};

/// Publication-only result projection over the exact selected call. The compact evaluator supplies
/// ordinary and recursively published operand types; implementations must consume selection facts
/// recorded at `origin`, never repeat lookup or overload selection.
pub trait SelectedResultPublicationSemantics {
    /// The abbreviations the result of the call selected at `origin` carries: the typealias the
    /// call constructs, and each alias in `written` (the call's written type arguments, in the
    /// declaration's formal order) at every place the declaration's result mentions that
    /// parameter. `published` is the call's published result when it is being republished: the
    /// arguments the call inferred for its alias are those it binds.
    fn call_result_abbreviations(
        &self,
        _origin: OriginId,
        _published: Option<ResolvedTy>,
        _written: &[Option<ResolvedTypeAbbreviation>],
    ) -> Option<ResolvedTypeAbbreviations> {
        None
    }

    /// The expectation under which the call selected at `origin` is checked again as a conditional
    /// branch beside `sibling`, when the call left a result-only formal open (`emptyMap()` beside
    /// `mapOf("O" to "K")`). `None` when the call fixed its result or no face of `sibling` binds it.
    fn open_result_expectation(
        &self,
        _scope: SignatureScope,
        _origin: OriginId,
        _sibling: ResolvedTy,
    ) -> Option<ResolvedTy> {
        None
    }

    fn call_result_publication(
        &self,
        _scope: SignatureScope,
        _origin: OriginId,
        _receiver: Option<(ResolvedTy, ResolvedTy)>,
        _arguments: &[(ResolvedTy, ResolvedTy)],
    ) -> Result<Option<ResolvedTy>, DiagnosticId> {
        Ok(None)
    }
}
