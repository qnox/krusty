//! The visible primary and secondary constructors a `this(...)` delegation can name.

use super::*;

impl Checker<'_> {
    /// A superclass constructor a `super(...)` delegation may name. A hidden constructor is not a
    /// candidate; visibility is unchanged from every other callable.
    pub(super) fn include_super_delegation_constructor(
        &self,
        constructor: &crate::libraries::LibraryMember,
        owner: TypeName,
    ) -> bool {
        !constructor.deprecated_hidden()
            && self.callable_accessible(
                constructor.visibility,
                owner,
                constructor.external_identity,
            )
    }

    pub(super) fn this_ctor_delegation_candidates(
        &self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        owner: Option<crate::fir::DeclarationId>,
        primary_params: &[Ty],
        secondary_params: &[Vec<Ty>],
        supports_default_abi: bool,
    ) -> Vec<CtorDelegationCandidate> {
        let mut candidates = Vec::new();
        let context_count = class
            .context_params
            .len()
            .min(primary_params.len().saturating_sub(class.props.len()));
        let hidden = |secondary, annotations: &[crate::ast::AnnotationRef]| {
            self.default_constructor_declaration(owner, secondary)
                .zip(self.resolved_index)
                .is_some_and(|(declaration, index)| {
                    index
                        .declaration_applied_annotations(declaration)
                        .iter()
                        .any(crate::types::ResolvedAnnotation::is_deprecated_hidden)
                })
                || annotations.iter().any(|annotation| {
                    let key = (annotation.span.lo, annotation.span.hi);
                    self.applied_annotations
                        .get(&key)
                        .is_some_and(|application| application.facts.deprecated_hidden)
                })
        };
        if let Some(annotations) = class
            .primary_ctor_annotations
            .as_ref()
            .filter(|annotations| !hidden(None, annotations))
        {
            candidates.push(CtorDelegationCandidate {
                visible: true,
                target: ResolvedCtorDelegationTarget::ThisPrimary {
                    params: primary_params.to_vec(),
                },
                context_count,
                param_names: class
                    .context_params
                    .iter()
                    .take(context_count)
                    .map(|parameter| parameter.name.clone())
                    .chain(class.props.iter().map(|parameter| parameter.name.clone()))
                    .collect(),
                defaults: std::iter::repeat_n(false, context_count)
                    .chain(
                        class
                            .props
                            .iter()
                            .map(|parameter| parameter.default.is_some()),
                    )
                    .collect(),
                vararg: class
                    .props
                    .iter()
                    .position(|parameter| parameter.is_vararg)
                    .map(|ordinal| ordinal + context_count),
                supports_default_abi,
                low_priority: self.has_low_priority_annotation(scope, annotations),
                parameter_constraints: primary_params
                    .iter()
                    .copied()
                    .map(Self::constructor_shape_constraint)
                    .collect(),
                implicit_integer_coercion: std::iter::repeat_n(false, context_count)
                    .chain(class.props.iter().map(|parameter| {
                        self.parameter_has_implicit_integer_coercion(scope, &parameter.annotations)
                    }))
                    .collect(),
                lambda_receivers: Self::semantic_lambda_receiver_flags(primary_params),
            });
        }
        for (index, constructor) in class.secondary_ctors.iter().enumerate() {
            if hidden(Some(index), &constructor.annotations) {
                continue;
            }
            let params = &secondary_params[index];
            let secondary_context_count = class
                .context_params
                .len()
                .min(params.len().saturating_sub(constructor.params.len()));
            candidates.push(CtorDelegationCandidate {
                visible: true,
                target: ResolvedCtorDelegationTarget::ThisSecondary {
                    index,
                    params: params.clone(),
                },
                context_count: secondary_context_count,
                param_names: class
                    .context_params
                    .iter()
                    .take(secondary_context_count)
                    .map(|parameter| parameter.name.clone())
                    .chain(
                        constructor
                            .params
                            .iter()
                            .map(|parameter| parameter.name.clone()),
                    )
                    .collect(),
                defaults: std::iter::repeat_n(false, secondary_context_count)
                    .chain(
                        constructor
                            .params
                            .iter()
                            .map(|parameter| parameter.default.is_some()),
                    )
                    .collect(),
                vararg: constructor
                    .params
                    .iter()
                    .position(|parameter| parameter.is_vararg)
                    .map(|ordinal| ordinal + secondary_context_count),
                supports_default_abi,
                low_priority: self.has_low_priority_annotation(scope, &constructor.annotations),
                parameter_constraints: params
                    .iter()
                    .copied()
                    .map(Self::constructor_shape_constraint)
                    .collect(),
                implicit_integer_coercion: std::iter::repeat_n(false, secondary_context_count)
                    .chain(constructor.params.iter().map(|parameter| {
                        self.parameter_has_implicit_integer_coercion(scope, &parameter.annotations)
                    }))
                    .collect(),
                lambda_receivers: Self::semantic_lambda_receiver_flags(params),
            });
        }
        candidates
    }
}
