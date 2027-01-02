//! Declaration-publication handoff for one callable already selected by signature semantics.

use super::{
    DeclarationId, DiagnosticId, OriginId, ResolvedTy, ResolvedTypeAbbreviation,
    ResolvedTypeAbbreviations, SignatureScope,
};

/// One operand a selected call was applied to: its published type and the typealias abbreviations
/// that type carries.
#[derive(Clone, Debug)]
pub struct AbbreviatedOperand {
    pub ty: ResolvedTy,
    pub abbreviations: Option<ResolvedTypeAbbreviations>,
    /// The operand is a lambda, described by the value its body yields.
    pub lambda_result: bool,
}

/// The call whose result abbreviations are asked for.
#[derive(Clone, Debug, Default)]
pub struct CallResultSite {
    /// The call's published result when it is being republished: the arguments the call inferred
    /// for its alias are those it binds.
    pub published: Option<ResolvedTy>,
    /// The result type the abbreviations are placed in.
    pub result: Option<ResolvedTy>,
    /// The receiver the call was selected on.
    pub receiver: Option<AbbreviatedOperand>,
    /// The arguments in source order; `None` where an argument was not typed on its own.
    pub arguments: Vec<Option<AbbreviatedOperand>>,
}

/// Publication-only result projection over the exact selected call. The compact evaluator supplies
/// ordinary and recursively published operand types; implementations must consume selection facts
/// recorded at `origin`, never repeat lookup or overload selection.
pub trait SelectedResultPublicationSemantics {
    /// The abbreviations a read of value parameter `index` of `declaration` carries from the
    /// parameter's declared type.
    fn declared_parameter_abbreviations(
        &self,
        declaration: DeclarationId,
        index: u32,
    ) -> Option<ResolvedTypeAbbreviations> {
        let _ = (declaration, index);
        None
    }

    /// The abbreviations the result of the call selected at `origin` carries: the typealias the
    /// call constructs, each alias in `written` (the call's written type arguments, in the
    /// declaration's formal order) at every place the declaration's result mentions that
    /// parameter, and for an inferred parameter the aliases of the operand that bound it.
    fn call_result_abbreviations(
        &self,
        _origin: OriginId,
        _written: &[Option<ResolvedTypeAbbreviation>],
        _site: &CallResultSite,
    ) -> Option<ResolvedTypeAbbreviations> {
        None
    }

    /// Whether the value of the call selected at `origin` is open, given how each source
    /// argument's type is settled.
    fn call_is_open(
        &self,
        _origin: OriginId,
        _arguments: &[crate::resolve::result_settling::Settling],
    ) -> bool {
        false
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
