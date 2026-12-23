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

pub(in crate::fir::body_check) use crate::libraries::intrinsic_const_numeric::is_intrinsic_const;

pub(super) struct ExternalCallTarget<'a> {
    pub(super) declaration: ExternalCallableId,
    pub(super) singleton_dispatch: Option<crate::types::TypeName>,
    pub(super) receiver: Option<Ty>,
    pub(super) declared_receiver: Option<Ty>,
    /// A selected member's receiver applied as its generic declaring class, as the checker
    /// published it on the selection.
    pub(super) declaring_receiver: Option<Ty>,
    pub(super) parameters: Vec<Ty>,
    pub(super) declared_parameters: Option<Vec<Ty>>,
    pub(super) inline_modifiers: Vec<crate::types::InlineParameterModifier>,
    pub(super) result: Ty,
    pub(super) declared_result: Option<Ty>,
    pub(super) overridden_results: &'a [Ty],
    pub(super) semantic_role: Option<crate::types::SemanticCallRole>,
    pub(super) intrinsic_const: bool,
    pub(super) numeric_unary: Option<crate::types::ConstUnaryNumeric>,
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
    pub(super) fake_override_siblings: Box<[crate::fir::ResolvedFunctionOverrideTarget]>,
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
    pub(in crate::fir::body_check) fake_override_siblings:
        Box<[crate::fir::ResolvedFunctionOverrideTarget]>,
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

/// How a selected external callable's parameter and inline-modifier slices represent an extension
/// receiver at the boundary between selection and checked FIR/backend lowering.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ExternalReceiverParameter<'a> {
    /// Non-extension callables whose declared parameters and inline modifiers already match.
    None,
    /// Top-level or companion extensions whose declared parameters already contain the receiver at
    /// `slot`, while call arguments keep it separate.
    RemoveFromDeclared { slot: usize },
    /// Singleton-dispatch extensions whose declared parameters already contain the receiver at
    /// `slot`, while member-style metadata modifiers omit that receiver slot.
    InsertIntoModifiersOnly { slot: usize },
    /// Member extensions whose generic value parameters and modifiers both omit the receiver
    /// parameter until it is inserted at `slot`.
    InsertIntoBoth {
        slot: usize,
        generic_sig: Option<&'a crate::libraries::GenericSig>,
        selected_receiver: Ty,
    },
}

/// Aligned declared parameter types and inline modifiers for one selected external call target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExternalParameterSignature {
    pub(crate) declared_parameters: Option<Vec<Ty>>,
    pub(crate) inline_modifiers: Vec<crate::types::InlineParameterModifier>,
}

/// Resolved declared parameter types and boxed inline modifiers for a checked external call target.
pub(in crate::fir::body_check) type ResolvedExternalParameterSignature = (
    Option<Box<[ResolvedTy]>>,
    Box<[crate::types::InlineParameterModifier]>,
);

impl ExternalParameterSignature {
    /// Align declared parameter types and inline modifiers for one selected external call target,
    /// returning an error if a callable's modifier or declared-parameter list fails to cover its
    /// receiver slot.
    pub(crate) fn from_selected(
        declared_params: Option<&[Ty]>,
        inline: crate::libraries::InlineKind,
        inline_modifiers: &[crate::types::InlineParameterModifier],
        receiver: ExternalReceiverParameter<'_>,
    ) -> Result<Self, crate::fir::BodyCheckFailureKind> {
        let declared_parameters = match receiver {
            ExternalReceiverParameter::None => declared_params.map(<[Ty]>::to_vec),
            ExternalReceiverParameter::RemoveFromDeclared { slot } => declared_params
                .map(|declared| {
                    if slot >= declared.len() {
                        return Err(crate::fir::BodyCheckFailureKind::UnsupportedCallShape);
                    }
                    let mut declared = declared.to_vec();
                    declared.remove(slot);
                    Ok(declared)
                })
                .transpose()?,
            ExternalReceiverParameter::InsertIntoModifiersOnly { slot } => declared_params
                .map(|declared| {
                    if slot >= declared.len() {
                        return Err(crate::fir::BodyCheckFailureKind::UnsupportedCallShape);
                    }
                    Ok(declared.to_vec())
                })
                .transpose()?,
            ExternalReceiverParameter::InsertIntoBoth {
                slot,
                generic_sig,
                selected_receiver,
            } => {
                let declared = declared_params
                    .ok_or(crate::fir::BodyCheckFailureKind::UnsupportedCallShape)?;
                if slot > declared.len() {
                    return Err(crate::fir::BodyCheckFailureKind::UnsupportedCallShape);
                }
                let mut declared = declared.to_vec();
                // Non-generic declarations carry no generic signature; the selected receiver is
                // already the declaration's own receiver type.
                let declared_receiver = generic_sig
                    .and_then(|sig| sig.receiver)
                    .unwrap_or(selected_receiver);
                declared.insert(slot, declared_receiver);
                Some(declared)
            }
        };
        let inline_modifiers = if !inline.can_inline() {
            Vec::new()
        } else {
            match receiver {
                ExternalReceiverParameter::None
                | ExternalReceiverParameter::RemoveFromDeclared { .. } => inline_modifiers.to_vec(),
                ExternalReceiverParameter::InsertIntoModifiersOnly { slot }
                | ExternalReceiverParameter::InsertIntoBoth { slot, .. } => {
                    if slot > inline_modifiers.len() {
                        return Err(crate::fir::BodyCheckFailureKind::UnsupportedCallShape);
                    }
                    let mut modifiers = inline_modifiers.to_vec();
                    modifiers.insert(slot, crate::types::InlineParameterModifier::None);
                    modifiers
                }
            }
        };
        Ok(Self {
            declared_parameters,
            inline_modifiers,
        })
    }

    /// Publish resolved declared parameter types and boxed inline modifiers for a checked
    /// external call target.
    pub(in crate::fir::body_check) fn resolve(
        self,
        resolved: impl Fn(Ty) -> Result<ResolvedTy, crate::fir::BodyCheckFailure>,
    ) -> Result<ResolvedExternalParameterSignature, crate::fir::BodyCheckFailure> {
        let declared_parameters = self
            .declared_parameters
            .map(|params| {
                params
                    .into_iter()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()
                    .map(Vec::into_boxed_slice)
            })
            .transpose()?;
        Ok((
            declared_parameters,
            self.inline_modifiers.into_boxed_slice(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::BodyCheckFailureKind;
    use crate::libraries::{GenericReturnPolicy, GenericSig, InlineKind};
    use crate::types::{InlineParameterModifier, TyParamName};

    #[test]
    fn external_parameter_signature_none_clears_modifiers_when_not_inline() {
        let declared = [Ty::Int, Ty::String];
        let modifiers = [
            InlineParameterModifier::Crossinline,
            InlineParameterModifier::Noinline,
        ];
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&declared),
                InlineKind::CanInline,
                &modifiers,
                ExternalReceiverParameter::None,
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![Ty::Int, Ty::String]),
                inline_modifiers: vec![
                    InlineParameterModifier::Crossinline,
                    InlineParameterModifier::Noinline,
                ],
            })
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&declared),
                InlineKind::None,
                &modifiers,
                ExternalReceiverParameter::None,
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![Ty::Int, Ty::String]),
                inline_modifiers: Vec::new(),
            })
        );
    }

    #[test]
    fn external_parameter_signature_remove_from_declared_validates_slot() {
        let declared = [Ty::String, Ty::Int];
        let modifiers = [InlineParameterModifier::Crossinline];
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&declared),
                InlineKind::MustInline,
                &modifiers,
                ExternalReceiverParameter::RemoveFromDeclared { slot: 0 },
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![Ty::Int]),
                inline_modifiers: vec![InlineParameterModifier::Crossinline],
            })
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&declared),
                InlineKind::MustInline,
                &modifiers,
                ExternalReceiverParameter::RemoveFromDeclared { slot: 2 },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
    }

    #[test]
    fn external_parameter_signature_insert_into_modifiers_only_validates_both_slices() {
        let declared = [Ty::String, Ty::Int];
        let modifiers = [InlineParameterModifier::Crossinline];
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&declared),
                InlineKind::CanInline,
                &modifiers,
                ExternalReceiverParameter::InsertIntoModifiersOnly { slot: 0 },
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![Ty::String, Ty::Int]),
                inline_modifiers: vec![
                    InlineParameterModifier::None,
                    InlineParameterModifier::Crossinline,
                ],
            })
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::String]),
                InlineKind::CanInline,
                &modifiers,
                ExternalReceiverParameter::InsertIntoModifiersOnly { slot: 1 },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::String, Ty::Int, Ty::Boolean]),
                InlineKind::CanInline,
                &modifiers,
                ExternalReceiverParameter::InsertIntoModifiersOnly { slot: 2 },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
    }

    #[test]
    fn external_parameter_signature_insert_into_both_prefers_generic_receiver_and_validates() {
        let formal = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let generic_sig = GenericSig {
            formals: vec![TyParamName::new("T")],
            formal_bounds: vec![Vec::new()],
            receiver: Some(formal),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            return_policy: GenericReturnPolicy::Exact,
        };
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::Int]),
                InlineKind::MustInline,
                &[InlineParameterModifier::Crossinline],
                ExternalReceiverParameter::InsertIntoBoth {
                    slot: 0,
                    generic_sig: Some(&generic_sig),
                    selected_receiver: Ty::String,
                },
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![formal, Ty::Int]),
                inline_modifiers: vec![
                    InlineParameterModifier::None,
                    InlineParameterModifier::Crossinline,
                ],
            })
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::Int]),
                InlineKind::MustInline,
                &[InlineParameterModifier::Noinline],
                ExternalReceiverParameter::InsertIntoBoth {
                    slot: 1,
                    generic_sig: None,
                    selected_receiver: Ty::String,
                },
            ),
            Ok(ExternalParameterSignature {
                declared_parameters: Some(vec![Ty::Int, Ty::String]),
                inline_modifiers: vec![
                    InlineParameterModifier::Noinline,
                    InlineParameterModifier::None,
                ],
            })
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                None,
                InlineKind::MustInline,
                &[],
                ExternalReceiverParameter::InsertIntoBoth {
                    slot: 0,
                    generic_sig: None,
                    selected_receiver: Ty::String,
                },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::Int]),
                InlineKind::MustInline,
                &[InlineParameterModifier::Crossinline],
                ExternalReceiverParameter::InsertIntoBoth {
                    slot: 2,
                    generic_sig: None,
                    selected_receiver: Ty::String,
                },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
        assert_eq!(
            ExternalParameterSignature::from_selected(
                Some(&[Ty::Int, Ty::Boolean]),
                InlineKind::MustInline,
                &[InlineParameterModifier::Crossinline],
                ExternalReceiverParameter::InsertIntoBoth {
                    slot: 2,
                    generic_sig: None,
                    selected_receiver: Ty::String,
                },
            ),
            Err(BodyCheckFailureKind::UnsupportedCallShape)
        );
    }
}
