//! Selected-constructor commitment and its origin-neutral declaration contract.

use crate::ast::ExprId;
use crate::libraries::{GenericSig, LibraryMember, LibraryType};
use crate::symbol_resolver::GSigBinds;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName, Visibility};

use super::{
    Checker, ClassSig, CtorDefaultValue, ResolvedContextArgument, SelectedArgumentBinding,
};

/// The declaration-owned generic shape shared by every selected constructor origin. Selection
/// normalizes source and provider declarations here; later publication consumes this record without
/// inspecting a constructor realization or querying a symbol provider again.
#[derive(Clone, Debug)]
pub(super) struct ConstructorDeclarationShape {
    pub(super) formals: Vec<crate::types::TyParamName>,
    pub(super) bounds: Vec<Ty>,
    pub(super) parameters: Vec<Ty>,
}

impl ConstructorDeclarationShape {
    pub(super) fn source(class: &ClassSig, parameters: Vec<Ty>) -> Self {
        Self {
            formals: crate::types::TyParamName::all(class.type_params()),
            bounds: class.type_param_bounds().clone(),
            parameters,
        }
    }

    pub(super) fn provider(classifier: &LibraryType, member: &LibraryMember) -> Self {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        Self {
            formals: crate::types::TyParamName::all(classifier.type_params()),
            bounds: classifier
                .type_param_bounds()
                .iter()
                .map(|bounds| bounds.first().copied().unwrap_or(any))
                .collect(),
            parameters: member.constructor_declaration_params().to_vec(),
        }
    }
}

/// Visibility and annotation provenance carried by a committed source constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceConstructorAccess {
    /// An explicitly declared primary or secondary constructor.
    Declared {
        visibility: Visibility,
        annotations: Vec<TypeName>,
    },
    /// Kotlin's implicit parameterless primary constructor for a class with no written constructors.
    Implicit { visibility: Visibility },
    /// Declaration facts for the selected constructor were missing during commitment.
    Missing,
}

#[derive(Clone, Debug)]
pub enum ResolvedConstructor {
    Source {
        owner: TypeName,
        stable_declaration: Option<crate::fir::DeclarationId>,
        access: SourceConstructorAccess,
        /// Explicit enclosing instance for `outer.Inner(...)`; implicit enclosing instances remain
        /// in the checker's ordinary implicit-receiver selection table.
        outer: Option<ExprId>,
        primary: bool,
        /// Already-selected implicit values for the constructor's leading context parameters.
        context_args: Vec<ResolvedContextArgument>,
        /// Declaration-owned parameter shapes before classifier type-argument substitution.
        /// Value enhancement consumes these with `argument_bindings`; it never reconstructs the
        /// constructor mapping from source syntax.
        declaration_params: Vec<Ty>,
        params: Vec<Ty>,
        argument_slots: Vec<usize>,
        /// Exact written-argument mapping selected by the frontend, including whether an argument
        /// is one expanded vararg element or the complete vararg array.
        argument_bindings: Vec<SelectedArgumentBinding>,
        argument_types: Vec<Ty>,
        omitted: Vec<usize>,
        vararg: Option<usize>,
        default_masks: Vec<i32>,
    },
    Plain {
        owner: TypeName,
        outer: Option<ExprId>,
        member: LibraryMember,
        /// Present only for a selected annotation-class constructor. This declaration-owned shape
        /// must cross into checked FIR because common lowering cannot query the symbol provider.
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        args: Vec<ExprId>,
    },
    PlainSlots {
        owner: TypeName,
        outer: Option<ExprId>,
        member: LibraryMember,
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
    },
    Synthetic {
        owner: TypeName,
        outer: Option<ExprId>,
        ctor: crate::symbol_resolver::SyntheticCtorCall,
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
        args: Vec<ExprId>,
    },
}

impl ResolvedConstructor {
    pub(crate) fn owner(&self) -> TypeName {
        match self {
            Self::Source { owner, .. }
            | Self::Plain { owner, .. }
            | Self::PlainSlots { owner, .. }
            | Self::Synthetic { owner, .. } => *owner,
        }
    }

    pub(super) fn bind_outer(&mut self, expression: ExprId) {
        match self {
            Self::Source { outer, .. }
            | Self::Plain { outer, .. }
            | Self::PlainSlots { outer, .. }
            | Self::Synthetic { outer, .. } => *outer = Some(expression),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedAnnotationConstruction {
    /// Annotation members in declaration/constructor order. Providers normalize Kotlin and Java
    /// declarations into this same semantic shape before constructor selection.
    pub members: Vec<(String, Ty)>,
    /// File-independent declaration defaults, parallel to `members`. These are declaration values,
    /// not evaluated call operands; checked FIR converts them into its compact retained form.
    pub defaults: Vec<Option<CtorDefaultValue>>,
}

/// Positive source commitment for the hidden operands of one selected local constructor.
#[derive(Clone, Debug)]
pub enum ConstructorCapturePlan {
    /// A call to this same local classifier reads its own finalized capture environment.
    OwnStorage(TypeName),
    Selected(Box<[ConstructorCaptureProjection]>),
}

#[derive(Clone, Debug)]
pub struct ConstructorCaptureProjection {
    pub(crate) required: crate::fir::ClassCaptureIdentity,
    pub(crate) source: ConstructorCaptureSource,
}

#[derive(Clone, Debug)]
pub(crate) enum ConstructorCaptureSource {
    /// A selected value or receiver beyond a class boundary crosses its exact checked capture.
    Captured,
    ClassStorage(super::ClassStorageSource),
    /// The resolver selected this exact same-named binding in its lexical namespace.
    Lexical {
        name: String,
        shadow_depth: u32,
        delegated: bool,
    },
    Receiver(super::ImplicitReceiverSelection),
}

/// Complete the argument-owned bindings of a dependency constructor before its expected result is
/// considered. Contravariant-only variables take their tightest recorded upper; a still-open class
/// variable may then be fixed through the constructed classifier's applied result supertype.
pub(super) fn initial_provider_bindings(
    source: &dyn SymbolSource,
    owner: TypeName,
    classifier: &LibraryType,
    expected: Option<Ty>,
    inferred: &GSigBinds,
    upper_only: &crate::fx_hash::HashSet<String>,
    tightest_upper: &GSigBinds,
) -> GSigBinds {
    let mut bindings = inferred.clone();
    for formal in upper_only {
        let binding = tightest_upper
            .get(formal.as_str())
            .copied()
            .unwrap_or(Ty::Nothing);
        bindings
            .entry(crate::types::TyParamName::new(formal))
            .or_insert(binding);
    }
    crate::symbol_resolver::seed_unbound_constructor_result_from_symbols(
        source,
        owner,
        classifier.type_params(),
        classifier.type_param_bounds(),
        expected,
        &mut bindings,
    );
    bindings
}

/// The already-checked selection evidence needed to reconsider nullable root bindings at the
/// constructor commitment boundary. Keeping these inputs together prevents that constructor-only
/// exception from becoming another generic-inference path.
pub(super) struct ExpectedConstructorBindingInputs<'a> {
    pub(super) source: &'a dyn SymbolSource,
    pub(super) signature: &'a GenericSig,
    pub(super) expected: Ty,
    pub(super) expected_bindings: &'a GSigBinds,
    pub(super) nullable_flexible_roots: &'a crate::fx_hash::HashSet<String>,
    pub(super) explicit_type_arguments: &'a [Ty],
    pub(super) actuals: &'a [(usize, usize, Ty, bool)],
    pub(super) vararg_index: Option<usize>,
}

impl Checker<'_> {
    /// Replace a provisional nullable binding only when an invariant expected constructor result
    /// owns that class variable and every written argument still fits the resulting Java flexible
    /// slot. Ordinary generic calls keep their nullable-root inference; this exception belongs to
    /// the declaration-owned result equality of a constructor.
    pub(super) fn retain_expected_flexible_constructor_bindings(
        &self,
        inputs: ExpectedConstructorBindingInputs<'_>,
        bindings: &mut GSigBinds,
    ) {
        let ExpectedConstructorBindingInputs {
            source,
            signature,
            expected,
            expected_bindings,
            nullable_flexible_roots,
            explicit_type_arguments,
            actuals,
            vararg_index,
        } = inputs;
        for formal in crate::symbol_resolver::expected_result_equality_formals(
            source,
            signature,
            expected,
            expected_bindings,
        ) {
            let Some(index) = signature
                .formals
                .iter()
                .position(|candidate| *candidate == formal)
            else {
                continue;
            };
            if !nullable_flexible_roots.contains(formal.as_str())
                || explicit_type_arguments
                    .get(index)
                    .is_some_and(|argument| *argument != Ty::Error)
            {
                continue;
            }
            let Some(&fixed) = expected_bindings.get(formal.as_str()) else {
                continue;
            };
            let mut trial = bindings.clone();
            trial.insert(crate::types::TyParamName::new(&formal), fixed);
            if !crate::symbol_resolver::generic_bindings_satisfy_bounds(
                signature,
                &trial,
                |actual, bound| self.generic_bound_admits(actual, bound),
            ) {
                continue;
            }
            let arguments_fit = actuals
                .iter()
                .all(|&(_, parameter_index, actual, whole_array)| {
                    let mut parameter = crate::symbol_resolver::ty_subst_keep_unbound(
                        signature.params[parameter_index],
                        &trial,
                    );
                    if vararg_index == Some(parameter_index) && !whole_array {
                        parameter = parameter.array_read_elem().unwrap_or(parameter);
                    }
                    self.receiver_is_assignable(actual, parameter)
                });
            if arguments_fit {
                *bindings = trial;
            }
        }
    }

    pub(super) fn discard_constructor_commitment(&mut self, call: ExprId) {
        self.resolved_constructors.remove(&call);
        if matches!(
            self.expr_lowers.get(&call),
            Some(super::ExprLowering::ConstructorCaptures(_))
        ) {
            self.expr_lowers.remove(&call);
        }
        self.discard_constructor_declaration_shape(call);
    }

    /// Normalized visibility and annotation provenance for a selected source constructor.
    pub(super) fn source_constructor_access(
        &self,
        class: &ClassSig,
        target: &super::ResolvedCtorDelegationTarget,
        stable_declaration: Option<crate::fir::DeclarationId>,
    ) -> SourceConstructorAccess {
        match target {
            super::ResolvedCtorDelegationTarget::ThisPrimary { .. } => {
                if class.primary_constructor_implicit {
                    return SourceConstructorAccess::Implicit {
                        visibility: class.primary_constructor_visibility,
                    };
                }
                if let Some(index) = self.resolved_index {
                    let Some(declaration) = stable_declaration else {
                        return SourceConstructorAccess::Missing;
                    };
                    let Some(header) = index.declaration_header(declaration) else {
                        return SourceConstructorAccess::Missing;
                    };
                    return SourceConstructorAccess::Declared {
                        visibility: header.visibility,
                        annotations: index.declaration_annotations(declaration).to_vec(),
                    };
                }
                SourceConstructorAccess::Declared {
                    visibility: class.primary_constructor_visibility,
                    annotations: class.primary_constructor_annotations.clone(),
                }
            }
            super::ResolvedCtorDelegationTarget::ThisSecondary {
                index: ctor_index, ..
            } => {
                if let Some(index) = self.resolved_index {
                    let Some(declaration) = stable_declaration else {
                        return SourceConstructorAccess::Missing;
                    };
                    let Some(header) = index.declaration_header(declaration) else {
                        return SourceConstructorAccess::Missing;
                    };
                    return SourceConstructorAccess::Declared {
                        visibility: header.visibility,
                        annotations: index.declaration_annotations(declaration).to_vec(),
                    };
                }
                match (
                    class.secondary_constructor_visibilities.get(*ctor_index),
                    class.secondary_constructor_annotations.get(*ctor_index),
                ) {
                    (Some(&visibility), Some(annotations)) => SourceConstructorAccess::Declared {
                        visibility,
                        annotations: annotations.clone(),
                    },
                    _ => SourceConstructorAccess::Missing,
                }
            }
            super::ResolvedCtorDelegationTarget::Super { .. } => SourceConstructorAccess::Missing,
        }
    }

    /// Commit the one semantic target and normalized declaration shape of a construction call.
    /// Rechecking during inference may have left an earlier callable probe for the same expression;
    /// that probe is not an alternative target and must not cross the checked boundary.
    pub(super) fn commit_constructor(
        &mut self,
        scope: &super::CheckerScope<'_>,
        call: ExprId,
        target: ResolvedConstructor,
        declaration: ConstructorDeclarationShape,
    ) {
        self.resolved_calls.remove(&call);
        if matches!(
            self.expr_lowers.get(&call),
            Some(super::ExprLowering::ConstructorCaptures(_))
        ) {
            self.expr_lowers.remove(&call);
        }
        if let Some(plan) = self.selected_constructor_capture_plan(scope, target.owner()) {
            self.expr_lowers.insert(
                call,
                super::ExprLowering::ConstructorCaptures(Box::new(plan)),
            );
        }
        self.record_constructor_declaration_shape(call, declaration);
        self.check_constructor_call_inline_access(call, &target);
        self.resolved_constructors.insert(call, target);
    }
}
