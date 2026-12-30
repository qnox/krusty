//! Superclass constructor candidates keep lexical parameters and a checked implementation.

use super::*;

impl Checker<'_> {
    pub(super) fn super_ctor_delegation_candidates(
        &mut self,
        current: Option<TypeName>,
    ) -> Vec<CtorDelegationCandidate> {
        let Some(current) = current else {
            return Vec::new();
        };
        let Some(applied_supertype) = self.applied_declared_supertype(current) else {
            // A class with no declared base still delegates to `kotlin/Any`, and a SECONDARY
            // constructor emits that call physically — so it needs the classpath constructor's
            // external identity, exactly as any other classpath base does. Resolving it here rather
            // than fabricating an identity-less candidate is what lets checked FIR name a target.
            let any = type_name("kotlin/Any");
            if let Some(identity) = self.resolved_type_name(any).and_then(|base| {
                base.constructors
                    .iter()
                    .find(|constructor| constructor.params.is_empty())
                    .and_then(|constructor| constructor.external_identity)
            }) {
                return vec![CtorDelegationCandidate {
                    visible: true,
                    target: ResolvedCtorDelegationTarget::Super {
                        owner: any,
                        params: Vec::new(),
                        declaration_params: Vec::new(),
                        implicit_outer: None,
                        stable_declaration: None,
                        external_identity: Some(identity),
                    },
                    context_count: 0,
                    param_names: Vec::new(),
                    defaults: Vec::new(),
                    vararg: None,
                    supports_default_abi: false,
                    low_priority: false,
                    parameter_constraints: Vec::new(),
                    implicit_integer_coercion: Vec::new(),
                    lambda_receivers: Vec::new(),
                }];
            }
            return vec![CtorDelegationCandidate {
                visible: true,
                target: ResolvedCtorDelegationTarget::Super {
                    owner: any,
                    params: Vec::new(),
                    declaration_params: Vec::new(),
                    implicit_outer: None,
                    stable_declaration: None,
                    external_identity: None,
                },
                context_count: 0,
                param_names: Vec::new(),
                defaults: Vec::new(),
                vararg: None,
                supports_default_abi: false,
                low_priority: false,
                parameter_constraints: Vec::new(),
                implicit_integer_coercion: Vec::new(),
                lambda_receivers: Vec::new(),
            }];
        };
        let Some(owner) = applied_supertype.non_null().kotlin_class_internal() else {
            return Vec::new();
        };
        let Some(base) = self.resolved_type_name(owner) else {
            return Vec::new();
        };
        let bindings = crate::symbol_resolver::classifier_bindings(&base, applied_supertype);
        let actual = self.module.expect_actual_alias(owner).and_then(|alias| {
            let target = self.resolved_type_name(alias.target)?;
            // Source constructors travel through the resolved declaration pair during lowering.
            // A library constructor has an external identity selected by the same header pass.
            target
                .stable_declaration
                .is_none()
                .then_some((alias.target, target))
        });
        let mut candidates = Vec::new();
        for constructor in &base.constructors {
            if !self.include_super_delegation_constructor(constructor, owner) {
                continue;
            }
            // An inaccessible constructor stays a candidate ranked below every accessible one,
            // so a call that only it can take reports the access error instead of finding none.
            let visible = self.constructor_visible(
                owner,
                constructor.visibility,
                constructor.external_identity,
            ) || self.suppresses_diagnostic("INVISIBLE_REFERENCE");
            let realized = match &actual {
                Some((actual_owner, target)) => {
                    let Some(paired) = constructor
                        .stable_declaration
                        .and_then(|expect| self.module.actualized_alias_callable(expect))
                        .and_then(|actual| {
                            target.constructors.iter().find(|constructor| {
                                constructor.external_identity == Some(actual.external)
                            })
                        })
                    else {
                        continue;
                    };
                    Some((*actual_owner, paired))
                }
                None => None,
            };
            let params = constructor
                .params
                .iter()
                .copied()
                .map(|parameter| {
                    crate::symbol_resolver::ty_subst_keep_unbound(parameter, &bindings)
                })
                .collect::<Vec<_>>();
            let parameter_count = params.len();
            let call_sig = Self::normalized_constructor_call_sig(constructor);
            crate::trace_compiler!(
                "fir",
                "provider constructor owner={owner} declaration={:?} params={:?} names={:?} defaults={:?} vararg={:?}",
                constructor.stable_declaration,
                constructor.params,
                call_sig.param_names,
                call_sig.param_defaults,
                call_sig.vararg_index,
            );
            let realized_constructor = realized.map_or(constructor, |(_, paired)| paired);
            let supports_default_abi = realized_constructor.default_realization.is_some()
                || realized_constructor.defaults_from_declaration;
            let (owner, selected) = realized.unwrap_or((owner, constructor));
            candidates.push(CtorDelegationCandidate {
                visible,
                target: ResolvedCtorDelegationTarget::Super {
                    owner,
                    params: params.clone(),
                    declaration_params: selected.constructor_declaration_params().to_vec(),
                    implicit_outer: base.outer_instance,
                    stable_declaration: selected.stable_declaration,
                    external_identity: selected.external_identity,
                },
                context_count: constructor.context_count,
                param_names: call_sig.param_names,
                defaults: call_sig.param_defaults.to_vec(),
                vararg: call_sig.vararg_index,
                supports_default_abi: selected.stable_declaration.is_some() || supports_default_abi,
                low_priority: constructor.annotations.contains(&crate::types::type_name(
                    "kotlin/internal/LowPriorityInOverloadResolution",
                )),
                parameter_constraints: constructor
                    .params
                    .iter()
                    .copied()
                    .map(Self::constructor_shape_constraint)
                    .collect(),
                implicit_integer_coercion: call_sig.implicit_integer_coercion.to_vec(),
                lambda_receivers: if call_sig.lambda_receiver_params.len() == parameter_count {
                    call_sig.lambda_receiver_params.to_vec()
                } else {
                    Self::semantic_lambda_receiver_flags(&params)
                },
            });
        }
        candidates
    }
}
