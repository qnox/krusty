//! Compact signature solving for classifier-associated declarations: `companion { … }` block
//! members, written `companion fun/val C.name`, and the receiver-less callables a classifier
//! exposes as `Classifier.name(...)` (a Java static method, an implicit enum `values`).
//!
//! These consume the provider queries the checker uses (`SymbolResolver::classifier_associated_*`,
//! `static_scope_associated_*`, and `classifier_call_candidates`) and select a function with the
//! ordinary receiver-less top-level selector, so the compact path and Pass 2 agree on which
//! declaration a reference names.

use super::postponed_argument_mapping::CallExpectationMatch;
use super::*;
use crate::types::TyKind;

/// The outcome of one associated rung in compact signature solving.
pub(super) enum AssociatedSignatureCall {
    /// The rung declares no associated function with this name.
    Absent,
    /// Candidates exist but none is applicable.
    Inapplicable,
    /// The selected declaration's result.
    Selected(crate::fir::ResolvedTy),
}

/// Arguments of one compact call, as the ordinary call path receives them.
pub(super) struct AssociatedSignatureArguments<'call, 'argument> {
    pub(super) arguments: &'call [crate::fir::ResolvedSigCallArgument<'argument>],
    pub(super) type_arguments: &'call [crate::fir::ResolvedTy],
    pub(super) trailing_lambda: bool,
    pub(super) expected: Option<crate::fir::ResolvedTy>,
}

/// The classifier call `Classifier.spelling(...)` a selection is about.
#[derive(Clone, Copy)]
pub(super) struct ClassifierCallee<'a>(
    pub(super) crate::fir::SignatureScope,
    pub(super) crate::types::TypeName,
    pub(super) &'a str,
);

impl ProductionSignatureSemantics<'_> {
    /// Select the ordinary callable family denoted by `Classifier.name(...)`. The shared resolver
    /// owns whether the declaration is a Java static, Kotlin companion instance/static, or an
    /// implicit enum callable; compact signature solving only consumes the selected semantic member
    /// and, for source declarations, demands its stable inferred result.
    pub(super) fn classifier_call_argument_expectations(
        &self,
        callee: ClassifierCallee<'_>,
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        type_arguments: &[crate::fir::ResolvedTy],
        trailing_lambda: bool,
        refresh_typed_postponed: bool,
    ) -> CallExpectationMatch {
        let ClassifierCallee(scope, classifier, spelling) = callee;
        let resolved_type_arguments: Vec<_> = type_arguments.iter().map(|a| a.get()).collect();
        let argument_names =
            crate::resolve::signature_call_expectations::probe_argument_names(arguments);
        self.with_resolver(scope, |resolver| {
            let (receiver, raw_candidates) = resolver.classifier_call_candidates(classifier, spelling)?;
            let candidates = Self::structurally_applicable_call_candidates(
                raw_candidates,
                &argument_names,
                arguments.len(),
                trailing_lambda,
            );
            if candidates.is_empty() {
                return None;
            }
            let shaped = Self::probe_call_arguments(&candidates, arguments, trailing_lambda)
                .and_then(|(kinds, _)| {
                    let callables = crate::libraries::Callables::from_parts(
                        crate::libraries::FunctionSet {
                            overloads: candidates.clone(),
                        },
                        crate::libraries::PropertySet::default(),
                    );
                    let selected = match resolver.select_receiver_function_with_params_tracking(
                        receiver,
                        spelling,
                        crate::symbol_resolver::FamilyArguments::Shared(&kinds),
                        &resolved_type_arguments,
                        &callables,
                        None,
                    ) {
                        crate::symbol_resolver::CandidateSelection::Selected((selected, _, _)) => {
                            selected
                        }
                        crate::symbol_resolver::CandidateSelection::None
                        | crate::symbol_resolver::CandidateSelection::Ambiguous => {
                            Self::uniquely_mapped_candidate(
                                &candidates,
                                arguments,
                                trailing_lambda,
                            )?
                        }
                    };
                    let beside_reference = arguments.iter().any(|arg| {
                        matches!(
                            arg,
                            crate::fir::SigCallArgumentProbe::PostponedCallableReference { .. }
                        )
                    });
                    let parameters = resolver
                        .contextual_call_parameters(
                            &selected,
                            &kinds,
                            &resolved_type_arguments,
                            beside_reference,
                        )
                        .unwrap_or_else(|| selected.applied_params().to_vec());
                    let bounds = if beside_reference {
                        crate::symbol_resolver::contextual_call_parameters::integer_literal_lower_bounds(
                            &selected, &kinds,
                        )
                    } else {
                        crate::fir::IntegerLiteralBounds::EMPTY
                    };
                    let parameters = parameters
                        .get(selected.context_count.min(parameters.len())..)
                        .unwrap_or_default()
                        .iter()
                        .copied();
                    let shapes =
                        crate::resolve::signature_call_expectations::functional_parameter_shapes(
                            resolver, &selected, parameters,
                        );
                    let inlined =
                        crate::resolve::signature_call_expectations::candidate_inlined_parameters(
                            &selected,
                            shapes.len(),
                        );
                    crate::resolve::signature_call_expectations::postponed_call_expectations(
                        arguments,
                        &shapes,
                        &selected.call_sig,
                        &inlined,
                        trailing_lambda,
                        &bounds,
                        refresh_typed_postponed,
                    )
                });
            Some(CallExpectationMatch::Matched(shaped.map_or_else(
                || crate::fir::SigCallArgumentProbe::unshaped(arguments, Self::failure),
                Ok,
            )))
        })
        .unwrap_or(CallExpectationMatch::Absent)
    }

    pub(super) fn select_classifier_call(
        &self,
        callee: ClassifierCallee<'_>,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        type_arguments: &[crate::fir::ResolvedTy],
        trailing_lambda: bool,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let ClassifierCallee(scope, classifier, spelling) = callee;
        let resolved_type_arguments = type_arguments
            .iter()
            .map(|argument| argument.get())
            .collect::<Vec<_>>();
        let selected = self.with_resolver(scope, |resolver| {
            let (receiver, candidates) =
                resolver.classifier_call_candidates(classifier, spelling)?;
            let (arguments, argument_types) =
                Self::mapped_call_arguments(&candidates, arguments, trailing_lambda)?;
            let member = resolver.select_classifier_callable_from_candidates(
                receiver,
                spelling,
                &arguments,
                &resolved_type_arguments,
                candidates,
            )?;
            Some((member, argument_types))
        });
        let Ok((member, argument_types)) = selected else {
            return Ok(None);
        };
        let receiver = member.receiver;
        if let Some(signature) =
            self.demanded_member_signature(member.member.stable_declaration, demand)?
        {
            return self
                .apply_demanded_member(
                    scope,
                    receiver,
                    &member.member,
                    &signature,
                    &argument_types,
                    &resolved_type_arguments,
                )
                .map(Some);
        }
        crate::fir::ResolvedTy::new(member.ret)
            .map(Some)
            .map_err(|_| Self::failure())
    }

    /// The classifier a companion-associated declaration is associated with.
    pub(super) fn declaration_associated_classifier(
        &self,
        declaration: crate::fir::DeclarationId,
    ) -> Option<crate::types::TypeName> {
        self.declaration_association(declaration)
            .map(|(classifier, _)| classifier)
    }

    /// The classifier whose lexical access `declaration` opens: a class's own, or the declaring
    /// classifier of a `companion { … }` block member, whose body is inside that classifier (a
    /// written `companion fun C.f` is outside `C`).
    pub(super) fn lexical_access_classifier(
        &self,
        declaration: crate::fir::DeclarationId,
    ) -> Option<crate::types::TypeName> {
        self.classifier_types
            .get(&declaration)
            .copied()
            .or_else(|| {
                self.declaration_association(declaration)
                    .filter(|(_, block_member)| *block_member)
                    .map(|(classifier, _)| classifier)
            })
    }

    /// A companion-associated declaration's classifier, and whether a block declared it.
    fn declaration_association(
        &self,
        declaration: crate::fir::DeclarationId,
    ) -> Option<(crate::types::TypeName, bool)> {
        let function = self
            .table
            .ext_funs
            .values()
            .flat_map(HashMap::values)
            .flatten()
            .find(|signature| signature.stable_declaration == Some(declaration))
            .filter(|signature| signature.is_companion_extension())
            .and_then(|signature| {
                Some((
                    signature.source_receiver?,
                    signature.is_companion_block_member(),
                ))
            });
        let property = || {
            self.table
                .ext_props
                .values()
                .flatten()
                .find(|property| property.stable_declaration == Some(declaration))
                .filter(|property| property.is_companion_extension)
                .map(|property| (property.receiver, property.is_companion_block_member))
        };
        function
            .or_else(property)
            .and_then(|(receiver, block)| Some((receiver.non_null().obj_internal()?, block)))
    }

    /// Classifiers whose static scope is open at `scope`, innermost first: the classifier of an
    /// enclosing companion-associated declaration, then the enclosing classes.
    fn static_scope_classifiers(
        &self,
        scope: crate::fir::SignatureScope,
    ) -> Vec<crate::types::TypeName> {
        let mut classifiers = Vec::new();
        let mut owner = Some(scope.owner);
        while let Some(declaration) = owner {
            if let Some(classifier) = self.declaration_associated_classifier(declaration) {
                if !classifiers.contains(&classifier) {
                    classifiers.push(classifier);
                }
            }
            owner = self.declaration_semantic_parent(declaration);
        }
        for classifier in self.lexical_class_names(scope) {
            if !classifiers.contains(&classifier) {
                classifiers.push(classifier);
            }
        }
        classifiers
    }

    /// The implicit rungs of `scope`, in the order the checker walks them.
    pub(super) fn implicit_rungs(
        &self,
        scope: crate::fir::SignatureScope,
    ) -> Vec<crate::resolve::implicit_rungs::ImplicitRung<Ty>> {
        let receivers = self
            .implicit_receivers(scope)
            .into_iter()
            .chain(self.enclosing_lexical_singleton_receivers(scope));
        crate::resolve::implicit_rungs::implicit_rungs(
            receivers,
            self.static_scope_classifiers(scope),
            |receiver| receiver.non_null().obj_internal(),
            |receiver| receiver.non_null().obj_internal(),
            |classifier| self.classifier_companion(classifier),
            self.prioritized_enum_entries(scope),
        )
    }

    /// `C.name(args)` naming `classifier`'s own associated functions.
    pub(super) fn select_qualified_associated_call(
        &self,
        scope: crate::fir::SignatureScope,
        classifier: crate::types::TypeName,
        spelling: &str,
        call: &AssociatedSignatureArguments<'_, '_>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<AssociatedSignatureCall, crate::fir::DiagnosticId> {
        let candidates = self
            .with_resolver(scope, |resolver| {
                Some(resolver.classifier_associated_callables(classifier, spelling))
            })
            .unwrap_or_default();
        self.select_associated_call(scope, spelling, candidates, call, demand)
    }

    /// `name(args)` resolved in `classifier`'s static scope: its own and its supertypes'
    /// associated functions, the nearest applicable classifier winning.
    pub(super) fn select_static_scope_call(
        &self,
        scope: crate::fir::SignatureScope,
        classifier: crate::types::TypeName,
        spelling: &str,
        call: &AssociatedSignatureArguments<'_, '_>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<AssociatedSignatureCall, crate::fir::DiagnosticId> {
        let candidates = self
            .with_resolver(scope, |resolver| {
                Some(resolver.static_scope_associated_callables(classifier, spelling))
            })
            .unwrap_or_default();
        self.select_associated_call(scope, spelling, candidates, call, demand)
    }

    /// Select among associated `candidates` one supertype distance at a time with the ordinary
    /// receiver-less selector, then demand the selected source declaration's signature.
    fn select_associated_call(
        &self,
        scope: crate::fir::SignatureScope,
        spelling: &str,
        candidates: Vec<crate::libraries::FunctionInfo>,
        call: &AssociatedSignatureArguments<'_, '_>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<AssociatedSignatureCall, crate::fir::DiagnosticId> {
        if candidates.is_empty() {
            return Ok(AssociatedSignatureCall::Absent);
        }
        let candidates = self.implicit_context_candidates(scope, candidates);
        let mut ranks = candidates
            .iter()
            .map(|candidate| candidate.receiver_rank)
            .collect::<Vec<_>>();
        ranks.sort_unstable();
        ranks.dedup();
        let resolved_type_arguments = call
            .type_arguments
            .iter()
            .map(|argument| argument.get())
            .collect::<Vec<_>>();
        let expected = call.expected.map(crate::fir::ResolvedTy::get);
        for rank in ranks {
            let tier = candidates
                .iter()
                .filter(|candidate| candidate.receiver_rank == rank)
                .cloned()
                .collect::<Vec<_>>();
            let Some((argument_kinds, argument_types)) =
                Self::mapped_call_arguments(&tier, call.arguments, call.trailing_lambda)
            else {
                continue;
            };
            let Ok((selected, callable)) = self.with_resolver(scope, |resolver| {
                resolver.select_top_level_function_candidates_with_expected(
                    spelling,
                    tier,
                    &argument_kinds,
                    &resolved_type_arguments,
                    expected,
                )
            }) else {
                continue;
            };
            if let Some(source) = selected.source_key {
                if let Some(signature) =
                    self.demanded_source_signature(selected.stable_declaration, demand)?
                {
                    let context_count = selected.context_count.min(signature.parameters.len());
                    let parameters = signature.parameters[context_count..]
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>();
                    self.record_scoped_argument_constraints(scope, &parameters, &argument_types);
                    return self
                        .apply_demanded_source_callable(
                            scope,
                            source,
                            super::demanded_source_call::DemandedSourceCall::with_mapped_arguments(
                                None,
                                &signature,
                                &argument_types,
                                &resolved_type_arguments,
                                expected,
                            ),
                        )
                        .map(AssociatedSignatureCall::Selected);
                }
            }
            return crate::fir::ResolvedTy::new(callable.ret)
                .map(AssociatedSignatureCall::Selected)
                .map_err(|_| Self::failure());
        }
        Ok(AssociatedSignatureCall::Inapplicable)
    }

    /// `::name` naming the nearest associated declaration of `classifier`'s static scope: a
    /// receiver-less function or property reference. An expected function type selects among the
    /// functions exactly as it does among top-level ones.
    pub(super) fn select_static_scope_reference(
        &self,
        scope: crate::fir::SignatureScope,
        (classifier, spelling): (crate::types::TypeName, &str),
        expected: Option<crate::fir::ResolvedTy>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let (functions, properties) = self
            .with_resolver(scope, |resolver| {
                Some((
                    resolver.static_scope_associated_callables(classifier, spelling),
                    resolver.static_scope_associated_properties(classifier, spelling),
                ))
            })
            .unwrap_or_default();
        self.select_associated_reference(scope, functions, properties, expected, demand)
    }

    /// `C::name` naming `classifier`'s own associated declaration, or a receiver-less callable from
    /// the same family as `C.name(...)` when an expected function type can select it. Qualified and
    /// open-static references use one selector so compact return inference cannot turn an
    /// overloaded function family into a missing member merely because the classifier has no
    /// same-named property.
    pub(super) fn select_qualified_associated_reference(
        &self,
        scope: crate::fir::SignatureScope,
        (classifier, spelling): (crate::types::TypeName, &str),
        expected: Option<crate::fir::ResolvedTy>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let expected_fun = match expected
            .map(|expected| expected.get().non_null())
            .map(Ty::kind)
        {
            Some(TyKind::Fun(expected)) => Some(expected),
            _ => None,
        };
        let (functions, statics, properties) = self
            .with_resolver(scope, |resolver| {
                let functions = resolver.classifier_associated_callables(classifier, spelling);
                let statics = expected_fun
                    .map(|_| {
                        receiverless_classifier_call_candidates(
                            resolver, classifier, spelling, &functions,
                        )
                    })
                    .unwrap_or_default();
                Some((
                    functions,
                    statics,
                    resolver.classifier_associated_properties(classifier, spelling),
                ))
            })
            .unwrap_or_default();
        if let Some(expected_fun) = expected_fun.filter(|_| !statics.is_empty()) {
            let mut candidates = functions.clone();
            candidates.extend(statics);
            match self
                .applicable_receiverless_reference_types(
                    scope,
                    candidates,
                    expected_fun,
                    crate::fir::IntegerLiteralBounds::empty(),
                    demand,
                )?
                .as_slice()
            {
                [selected] => {
                    return crate::fir::ResolvedTy::new(*selected)
                        .map(Some)
                        .map_err(|_| Self::failure());
                }
                [] => {}
                [_, _, ..] => return Err(Self::failure()),
            }
        }
        self.select_associated_reference(scope, functions, properties, expected, demand)
    }

    fn select_associated_reference(
        &self,
        scope: crate::fir::SignatureScope,
        functions: Vec<crate::libraries::FunctionInfo>,
        properties: Vec<crate::libraries::PropertyInfo>,
        expected: Option<crate::fir::ResolvedTy>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        if let (false, Some(TyKind::Fun(expected))) = (
            functions.is_empty(),
            expected
                .map(|expected| expected.get().non_null())
                .map(Ty::kind),
        ) {
            return self
                .select_receiverless_function_reference(
                    scope,
                    functions,
                    expected,
                    crate::fir::IntegerLiteralBounds::empty(),
                    demand,
                )
                .map(Some);
        }
        if let Some(nearest) = functions
            .iter()
            .map(|function| function.receiver_rank)
            .min()
        {
            let mut nearest = functions
                .into_iter()
                .filter(|function| function.receiver_rank == nearest);
            let (Some(function), None) = (nearest.next(), nearest.next()) else {
                return Err(Self::failure());
            };
            let (params, ret) =
                match self.demanded_source_signature(function.stable_declaration, demand)? {
                    Some(signature) => (
                        signature
                            .parameters
                            .iter()
                            .map(|parameter| parameter.get())
                            .collect(),
                        signature.result.get(),
                    ),
                    None => (function.callable.params.clone(), function.callable.ret),
                };
            let reference = if function.callable.suspend {
                Ty::fun_suspend(params, ret)
            } else {
                Ty::fun(params, ret)
            };
            return crate::fir::ResolvedTy::new(reference)
                .map(Some)
                .map_err(|_| Self::failure());
        }
        let Some(nearest) = properties
            .iter()
            .map(|property| property.receiver_rank)
            .min()
        else {
            return Ok(None);
        };
        let mutable = properties
            .iter()
            .any(|property| property.receiver_rank == nearest && property.setter.is_some());
        let Some(value) = self.associated_property_result(properties, demand)? else {
            return Ok(None);
        };
        let reference = self
            .table
            .libraries
            .property_reference_type(0, mutable, &[value.result.get()])
            .ok_or_else(Self::failure)?;
        crate::fir::ResolvedTy::new(reference)
            .map(Some)
            .map_err(|_| Self::failure())
    }

    /// The nested classifier `Outer.spelling` selects through the ordinary nested-classifier lookup.
    pub(super) fn selected_nested_classifier(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        spelling: &str,
    ) -> Result<crate::types::TypeName, crate::fir::DiagnosticId> {
        self.with_resolver(scope, |resolver| {
            match resolver.nested_classifier(receiver, spelling) {
                crate::symbol_resolver::CandidateSelection::Selected(classifier) => {
                    Some(classifier)
                }
                crate::symbol_resolver::CandidateSelection::Ambiguous
                | crate::symbol_resolver::CandidateSelection::None => None,
            }
        })
    }

    /// `C.name` naming `classifier`'s own associated property.
    pub(super) fn select_qualified_associated_property(
        &self,
        scope: crate::fir::SignatureScope,
        classifier: crate::types::TypeName,
        spelling: &str,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<SelectedValue>, crate::fir::DiagnosticId> {
        let properties = self
            .with_resolver(scope, |resolver| {
                Some(resolver.classifier_associated_properties(classifier, spelling))
            })
            .unwrap_or_default();
        self.associated_property_result(properties, demand)
    }

    /// `name` read in `classifier`'s static scope: the nearest classifier's associated property.
    pub(super) fn select_static_scope_property(
        &self,
        scope: crate::fir::SignatureScope,
        classifier: crate::types::TypeName,
        spelling: &str,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<SelectedValue>, crate::fir::DiagnosticId> {
        let properties = self
            .with_resolver(scope, |resolver| {
                Some(resolver.static_scope_associated_properties(classifier, spelling))
            })
            .unwrap_or_default();
        self.associated_property_result(properties, demand)
    }

    fn associated_property_result(
        &self,
        properties: Vec<crate::libraries::PropertyInfo>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Option<SelectedValue>, crate::fir::DiagnosticId> {
        let Some(nearest) = properties
            .iter()
            .map(|property| property.receiver_rank)
            .min()
        else {
            return Ok(None);
        };
        let mut nearest = properties
            .into_iter()
            .filter(|property| property.receiver_rank == nearest);
        let (Some(property), None) = (nearest.next(), nearest.next()) else {
            return Err(Self::failure());
        };
        let enum_entry = self
            .classifier_has_enum_entry(property.owner, &property.name)
            .then(|| SelectedEnumEntry {
                classifier: property.owner,
                name: property.name.clone(),
            });
        let selected = match self.demanded_source_signature(property.stable_declaration, demand)? {
            Some(signature) => SelectedValue::declared(signature),
            None => SelectedValue::property(&property)?,
        };
        Ok(Some(SelectedValue {
            enum_entry,
            ..selected
        }))
    }
}

/// Receiver-less members of the `Classifier.name(...)` family that are not already published as
/// associated declarations. A Java static method lives in that family and has no value receiver.
/// Candidates keep their declaration kind; the receiver-less selector consumes the normalized
/// family directly.
fn receiverless_classifier_call_candidates(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    classifier: crate::types::TypeName,
    spelling: &str,
    already: &[crate::libraries::FunctionInfo],
) -> Vec<crate::libraries::FunctionInfo> {
    let Some((_, candidates)) = resolver.classifier_call_candidates(classifier, spelling) else {
        return Vec::new();
    };
    candidates
        .into_iter()
        .filter(|candidate| candidate.semantic_receiver().is_none())
        .filter(|candidate| resolver.non_member_callable_accessible(candidate))
        .filter(|candidate| {
            !already
                .iter()
                .any(|existing| existing.stable_declaration == candidate.stable_declaration)
        })
        .collect()
}
