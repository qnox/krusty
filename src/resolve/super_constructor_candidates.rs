//! Source-level superclass constructor candidates and their recorded platform targets.

use super::*;

impl Checker<'_> {
    /// Whether `actual`, a constructor of the class the `actual typealias` `alias` names, realizes
    /// `expect`, a constructor of the `expect` class `expect_class`: both take the same parameters
    /// once the formals of each class are written as the alias's own, so a generic `expect` class
    /// pairs through the arguments its alias applies to its target.
    fn actual_constructor_realizes(
        &self,
        expect_class: &crate::libraries::LibraryType,
        expect: &crate::libraries::LibraryMember,
        alias: &crate::libraries::AliasExpansion,
        actual_class: &crate::libraries::LibraryType,
        actual: &crate::libraries::LibraryMember,
    ) -> bool {
        use crate::types::{TyParamBindings, TyParamName};
        if actual.context_count != expect.context_count
            || (actual.external_identity.is_none() && actual.stable_declaration.is_none())
        {
            return false;
        }
        // An `actual typealias` applies its target to its own formals, in order, so each formal
        // is read off the expansion and both classes' parameters are written in them.
        let arguments = alias.expansion.type_args();
        if arguments.len() != alias.formals.len() || arguments.iter().any(|a| !a.is_ty_param()) {
            return false;
        }
        let expect_bindings: TyParamBindings = expect_class
            .type_params
            .iter()
            .map(TyParamName::from)
            .zip(arguments.iter().copied())
            .collect();
        let actual_bindings =
            crate::symbol_resolver::classifier_bindings(actual_class, alias.expansion);
        let shapes = |parameters: &[Ty], bindings: &TyParamBindings| {
            parameters
                .iter()
                .map(|&parameter| parameter.substitute_erased(bindings))
                .collect::<Vec<_>>()
        };
        let mut expected =
            shapes(expect.constructor_declaration_params(), &expect_bindings).into_iter();
        let realized = shapes(actual.constructor_declaration_params(), &actual_bindings);
        expected.len() == realized.len()
            && expected
                .by_ref()
                .zip(realized)
                .all(|(expect, actual)| self.realize_expected_type(expect) == actual)
    }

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
        // A common source selects among the constructors of an `expect` class, yet every target
        // realizes the `actual typealias` that actualizes it. When that alias names a library
        // class, the pairing of each constructor is declaration evidence the common selection
        // cannot see, so it is made here against the alias target's own constructors.
        let actual = self.module.expect_actual_alias(owner).and_then(|alias| {
            self.resolved_type_name(alias.target)
                .map(|target| (alias, target))
        });
        let mut candidates = Vec::new();
        for constructor in &base.constructors {
            if !self.include_super_delegation_constructor(constructor, owner) {
                continue;
            }
            let realized = match &actual {
                Some((alias, target)) => {
                    let mut matches = target.constructors.iter().filter(|actual| {
                        self.actual_constructor_realizes(&base, constructor, alias, target, actual)
                    });
                    match (matches.next(), matches.next()) {
                        (Some(paired), None) => Some((alias.target, paired)),
                        _ => continue,
                    }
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
            let supports_default_abi = realized
                .map_or(constructor, |(_, paired)| paired)
                .default_realization
                .is_some();
            let (owner, selected) = realized.unwrap_or((owner, constructor));
            candidates.push(CtorDelegationCandidate {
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

    /// Compare the written expect type's full shape in the actual view. Common call checking
    /// continues to use the original shape and can distinguish two expects of the same target.
    fn realize_expected_type(&self, ty: Ty) -> Ty {
        crate::types::ty_map_classifier_applications(ty, &|classifier, arguments| {
            let Some(alias) = self.module.expect_actual_alias(classifier) else {
                return Ty::obj_args_name(classifier, arguments);
            };
            if alias.formals.len() != arguments.len() {
                return Ty::Error;
            }
            let bindings = alias
                .formals
                .iter()
                .map(crate::types::TyParamName::from)
                .zip(arguments.iter().copied())
                .collect();
            crate::types::ty_subst_alias_expansion(alias.expansion, &bindings)
        })
    }
}
