//! The constructors a `this(...)` delegation can name: its class's primary and secondary constructors.

use super::*;

/// What a `this(...)` delegation's candidate list is built for.
#[derive(Clone, Copy)]
pub(super) struct ThisCandidatePolicy {
    /// Whether a candidate may be reached with an omitted default parameter.
    pub(super) supports_default_abi: bool,
    /// Whether the delegating constructor is listed, as when a failure is reported against every
    /// constructor `this(...)` could name.
    pub(super) include_self: bool,
}

impl Checker<'_> {
    pub(super) fn this_ctor_delegation_candidates(
        &self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        secondary: usize,
        primary_params: &[Ty],
        secondary_params: &[Vec<Ty>],
        policy: ThisCandidatePolicy,
    ) -> Vec<CtorDelegationCandidate> {
        let ThisCandidatePolicy {
            supports_default_abi,
            include_self,
        } = policy;
        let mut candidates = Vec::new();
        let context_count = class
            .context_params
            .len()
            .min(primary_params.len().saturating_sub(class.props.len()));
        if class.primary_ctor_annotations.is_some() {
            candidates.push(CtorDelegationCandidate {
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
                low_priority: class
                    .primary_ctor_annotations
                    .as_ref()
                    .is_some_and(|annotations| {
                        self.has_low_priority_annotation(scope, annotations)
                    }),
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
            if index == secondary && !include_self {
                continue;
            }
            let params = &secondary_params[index];
            let secondary_context_count = class
                .context_params
                .len()
                .min(params.len().saturating_sub(constructor.params.len()));
            candidates.push(CtorDelegationCandidate {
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
