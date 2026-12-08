//! Checked call target shapes shared by call selection and FIR publication.

use crate::fir::{ExternalCallableId, FirCallTarget, FirTypeSubstitution, ResolvedTy};
use crate::types::Ty;

pub(in crate::fir::body_check) struct MemberExtensionFirTarget {
    pub(in crate::fir::body_check) target: FirCallTarget,
    pub(in crate::fir::body_check) substitutions: Box<[FirTypeSubstitution]>,
    /// Source-visible semantic parameters. The external target separately inserts its extension
    /// receiver into the provider parameter list.
    pub(in crate::fir::body_check) parameters: Vec<Ty>,
    pub(in crate::fir::body_check) extension_parameter: Option<u32>,
    /// The extension receiver parameter's type as the checker applied it, which an explicit
    /// receiver argument is converted to.
    pub(in crate::fir::body_check) extension_receiver: Ty,
    /// The vararg among the parameters the call's source arguments address. The selected call
    /// records it among all declared parameters, contexts included.
    pub(in crate::fir::body_check) argument_vararg: Option<super::ArgumentVararg>,
}

/// The declaration's annotations mark it `@IntrinsicConstEvaluation`: kotlinc evaluates a call to
/// it whose operands are constants.
pub(in crate::fir::body_check) fn is_intrinsic_const(
    annotations: &[crate::types::TypeName],
) -> bool {
    annotations.contains(&crate::types::wk::intrinsic_const_evaluation())
}

pub(super) struct ExternalCallTarget<'a> {
    pub(super) declaration: ExternalCallableId,
    pub(super) singleton_dispatch: Option<crate::types::TypeName>,
    pub(super) receiver: Option<Ty>,
    pub(super) declared_receiver: Option<Ty>,
    /// A selected member's receiver applied as its generic declaring class, as the checker
    /// published it on the selection.
    pub(super) declaring_receiver: Option<Ty>,
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
    pub(super) declared_result: Option<Ty>,
    pub(super) overridden_results: &'a [Ty],
    pub(super) semantic_role: Option<crate::types::SemanticCallRole>,
    pub(super) intrinsic_const: bool,
    pub(super) overridden_declarations: &'a [crate::types::OverriddenDeclaration],
    pub(super) suspend: bool,
    pub(super) inline: crate::libraries::InlineKind,
    pub(super) inline_plan: Option<&'a crate::libraries::InlineBodyPlan>,
    pub(super) inline_receiver_parameter: Option<usize>,
    /// Declaration signature whose unsubstituted receiver and parameters the inline plan keeps.
    pub(super) inline_signature: Option<&'a crate::libraries::GenericSig>,
    pub(super) reified_type_parameter_ordinals: &'a [u32],
}

/// A member or extension operator selected in expression position, before its source operands
/// are mapped onto the checked call. These facts travel together from selection to argument
/// mapping.
pub(super) struct ExpressionMemberOperatorTarget {
    pub(super) target: FirCallTarget,
    pub(super) substitutions: Box<[FirTypeSubstitution]>,
    pub(super) extension: bool,
    pub(super) context_arguments: Vec<Option<crate::resolve::ResolvedContextArgument>>,
    /// The vararg among the parameters the call's source arguments address.
    pub(super) vararg_index: Option<super::ArgumentVararg>,
    pub(super) parameters: Vec<Ty>,
}

/// One already-selected operator target. Context parameters stay separate while source operands
/// are mapped, then join the value parameters in the checked call's semantic parameter list.
pub(in crate::fir::body_check) struct SelectedOperatorTarget {
    pub(in crate::fir::body_check) target: FirCallTarget,
    pub(in crate::fir::body_check) extension: bool,
    pub(in crate::fir::body_check) context_parameters: Box<[ResolvedTy]>,
    pub(in crate::fir::body_check) value_parameters: Box<[ResolvedTy]>,
    pub(in crate::fir::body_check) vararg: Option<super::ArgumentVararg>,
    pub(in crate::fir::body_check) context_arguments:
        Vec<Option<crate::resolve::ResolvedContextArgument>>,
}

impl SelectedOperatorTarget {
    pub(in crate::fir::body_check) fn parameter_types(&self) -> Box<[ResolvedTy]> {
        self.context_parameters
            .iter()
            .chain(self.value_parameters.iter())
            .copied()
            .collect()
    }
}
