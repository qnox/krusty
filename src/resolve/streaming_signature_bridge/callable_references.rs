//! Callable-reference selection that is independent of parser-owned expressions.
//!
//! Compact signature evaluation supplies an expected function shape. This module resolves source
//! type-alias constructor references against the same constructor/SAM declarations and callable
//! adaptation plan used by checked bodies, then returns only the contextual function type.

use super::super::callable_reference_selection::{self as reference_selection, AdaptedRefArgument};
use super::super::extension_reference_selection::{
    select_extension_reference, ExtensionReferenceChoice, ExtensionReferenceRules,
};
use super::super::reference_context_arguments::bound_reference_contexts;
use super::*;
use crate::fir::SignatureSemantics as _;
use crate::resolve::implicit_rungs::ImplicitRung;
use crate::types::TyKind;

pub(super) type ValueReferenceCandidates = (
    crate::fir::ResolvedTy,
    bool,
    Option<crate::symbol_resolver::ResolvedPropertyRef>,
    Vec<crate::libraries::FunctionInfo>,
    Vec<crate::libraries::FunctionInfo>,
);

impl ProductionSignatureSemantics<'_> {
    pub(super) fn callable_reference_signature(
        &self,
        scope: crate::fir::SignatureScope,
        spelling: &str,
        origin: crate::fir::OriginId,
        expected: &crate::fir::SigCallArgumentExpectation,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let integer_literal_bounds = &expected.integer_literal_bounds;
        let expected_ty = expected.ty;
        // Receiver-less `::x` binds at the first applicable implicit receiver rung, or names an
        // associated declaration of an open static scope.
        for rung in self.implicit_rungs(scope) {
            let receiver = match rung {
                ImplicitRung::PrioritizedClassifierProperties(_) => continue,
                crate::resolve::implicit_rungs::ImplicitRung::StaticScope(classifier) => {
                    if let Some(selected) = self.select_static_scope_reference(
                        scope,
                        (classifier, spelling),
                        expected_ty,
                        demand,
                    )? {
                        return Ok(selected);
                    }
                    continue;
                }
                crate::resolve::implicit_rungs::ImplicitRung::Receiver(receiver) => receiver,
            };
            let receiver = crate::fir::ResolvedTy::new(receiver).map_err(|_| Self::failure())?;
            if let Ok(selected) = self.select_bound_callable_reference(
                scope, spelling, origin, receiver, false, expected, demand,
            ) {
                return Ok(selected);
            }
        }
        if let Some(expected_ty) = expected_ty {
            let expected_function = crate::symbol_resolver::classifier_callable_signature(
                &*self.table.libraries,
                expected_ty.get().non_null(),
            );
            if let Some(selected) =
                self.classifier_constructor_reference(scope, spelling, expected_ty)
            {
                return Ok(selected);
            }
            let Some(TyKind::Fun(expected)) = expected_function.map(|ty| ty.kind()) else {
                // A non-functional expectation cannot shape a reference; infer its natural type.
                return self.callable_reference_signature(
                    scope,
                    spelling,
                    origin,
                    &crate::fir::SigCallArgumentExpectation::default(),
                    demand,
                );
            };
            if let Ok(property) = self.with_resolver(scope, |resolver| {
                let crate::symbol_resolver::Symbol::Member(facets) = resolver.resolve_symbol(
                    crate::symbol_resolver::SymRecv::TopLevel,
                    spelling,
                    &[],
                    &[],
                )?
                else {
                    return None;
                };
                let properties = facets
                    .values
                    .into_iter()
                    .filter(|property| {
                        property.kind == crate::libraries::PropKind::TopLevel
                            && property.context_count == 0
                    })
                    .collect::<Vec<_>>();
                match properties.as_slice() {
                    [property] => Some(property.clone()),
                    [] | [_, _, ..] => None,
                }
            }) {
                let result =
                    match self.demanded_source_signature(property.stable_declaration, demand)? {
                        Some(signature) => signature.result.get(),
                        None => property.ty,
                    };
                if let Some(contextual) = self.contextual_callable_reference_type(
                    scope,
                    &[],
                    result,
                    Some(expected_ty),
                    true,
                )? {
                    return Ok(contextual);
                }
            }
            let candidates = self.with_resolver(scope, |resolver| {
                Some(resolver.accessible_top_level_candidates(spelling))
            })?;
            // A reference expected as `KFunctionN<..>` is that reflective type; only a
            // function-typed expectation keeps the function shape.
            let keep_shape = expected_ty.get().non_null().is_fun();
            return self.select_receiverless_function_reference(
                scope,
                candidates,
                expected,
                integer_literal_bounds,
                keep_shape,
                demand,
            );
        }
        // A receiver-less property reference (`::x`) is selected from the same import-scope
        // property candidates as an ordinary value read. Its reflective result type depends on the
        // property's semantic type, so demand an inferred source property before constructing
        // `KProperty0<T>`/`KMutableProperty0<T>`.
        let facets = self.with_resolver(scope, |resolver| {
            let crate::symbol_resolver::Symbol::Member(facets) = resolver.resolve_symbol(
                crate::symbol_resolver::SymRecv::TopLevel,
                spelling,
                &[],
                &[],
            )?
            else {
                return None;
            };
            Some(facets)
        });
        let binds_contexts = self.headers.scopes.binds_reference_contexts(scope.source);
        let properties = facets
            .iter()
            .flat_map(|facets| &facets.values)
            .filter(|property| {
                property.kind == crate::libraries::PropKind::TopLevel
                    && (property.context_count == 0 || binds_contexts)
            });
        if let [property] = properties.collect::<Vec<_>>().as_slice() {
            let result =
                match self.demanded_source_signature(property.stable_declaration, demand)? {
                    Some(signature) => signature.result.get(),
                    None => property.ty,
                };
            let ty = self
                .top_level_property_reference_type(scope, property, result)
                .ok_or_else(Self::failure)?;
            return crate::fir::ResolvedTy::new(ty).map_err(|_| Self::failure());
        }
        let selected = facets.and_then(|facets| {
            let candidates = facets
                .overloads
                .into_iter()
                .filter(|candidate| candidate.kind == crate::libraries::FnKind::TopLevel)
                .collect::<Vec<_>>();
            match candidates.as_slice() {
                [selected] => Ok(selected.clone()),
                [] | [_, _, ..] => Err(Self::failure()),
            }
        });
        let selected = match selected {
            Ok(selected) => selected,
            Err(failure) => {
                // `::A` names a CLASS, not a function: the reference is to its constructor, whose
                // type is `(constructor parameters) -> A`. Constructor parameters always carry
                // declared types, so this needs no demand-driven inference.
                let classifier = self.with_resolver(scope, |resolver| {
                    match resolver.classifier_in_scope(spelling) {
                        crate::symbol_resolver::CandidateSelection::Selected(classifier) => {
                            Some(classifier)
                        }
                        crate::symbol_resolver::CandidateSelection::Ambiguous
                        | crate::symbol_resolver::CandidateSelection::None => None,
                    }
                });
                let Ok(classifier) = classifier else {
                    return Err(failure);
                };
                let Some(declaration) = self.table.classes.get(&classifier) else {
                    return Err(failure);
                };
                let module =
                    crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
                let source = self.source_over(&module);
                if let Some(sam) = crate::symbol_resolver::semantic_sam_signature(
                    &source,
                    Ty::obj_name(classifier),
                ) {
                    let operand = Ty::fun_with_shape(
                        sam.params,
                        sam.ret,
                        sam.context_count,
                        sam.has_receiver,
                        sam.suspend,
                    );
                    return crate::fir::ResolvedTy::new(Ty::obj_args(
                        "kotlin/reflect/KFunction1",
                        &[operand, Ty::obj_name(classifier)],
                    ))
                    .map_err(|_| Self::failure());
                }
                // With no expected type, a callable reference has a REFLECTIVE type
                // (`KFunction1<P, A>`), not a plain function type. Publishing the plain shape makes
                // every use site cast a lambda to `kotlin.reflect.KFunction` and fail at run time.
                let mut arguments = declaration.ctor_params.clone();
                arguments.push(Ty::obj_name(classifier));
                let reflective =
                    format!("kotlin/reflect/KFunction{}", declaration.ctor_params.len());
                return Self::resolved(Ty::obj_args(&reflective, &arguments));
            }
        };
        let (parameters, result) =
            match self.demanded_source_signature(selected.stable_declaration, demand)? {
                Some(signature) => (
                    signature
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>(),
                    signature.result.get(),
                ),
                None => {
                    if selected
                        .generic_sig
                        .as_ref()
                        .is_some_and(|signature| !signature.formals.is_empty())
                    {
                        return Err(Self::failure());
                    }
                    let mut parameters = selected.semantic_params().into_owned();
                    if let Some(receiver) = selected.semantic_receiver() {
                        parameters.insert(selected.context_count.min(parameters.len()), receiver);
                    }
                    (parameters, selected.callable.ret)
                }
            };
        self.inferred_function_reference_type(&selected, parameters, result, binds_contexts)
    }

    /// Candidate sets for a value reference's lookup steps in shared classifier-reference order.
    pub(super) fn value_reference_candidate_steps(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: crate::fir::ResolvedTy,
        unbound: bool,
        expects_function: bool,
        spelling: &str,
    ) -> Result<Vec<ValueReferenceCandidates>, crate::fir::DiagnosticId> {
        self.with_resolver(scope, |resolver| {
            let steps: Vec<_> = resolver
                .value_reference_candidate_steps(
                    receiver.get(),
                    unbound,
                    expects_function,
                    spelling,
                )?
                .into_iter()
                .filter_map(|step| {
                    let step_receiver = crate::fir::ResolvedTy::new(step.receiver).ok()?;
                    Some((
                        step_receiver,
                        step.unbound,
                        step.property,
                        step.overloads,
                        step.inaccessible_extensions,
                    ))
                })
                .collect();
            (!steps.is_empty()).then_some(steps)
        })
    }

    /// Binding contexts does not erase a standalone reference's reflective type. Its published
    /// signature has only the unbound value parameters, the same as the checked expression.
    pub(super) fn inferred_function_reference_type(
        &self,
        selected: &crate::libraries::FunctionInfo,
        mut parameters: Vec<Ty>,
        result: Ty,
        binds_contexts: bool,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let contexts =
            bound_reference_contexts(binds_contexts, selected.context_count).min(parameters.len());
        drop(parameters.drain(..contexts));
        let function = Ty::fun_with_shape(
            parameters,
            result,
            selected.context_count - contexts,
            selected.is_extension(),
            selected.callable.suspend,
        );
        self.reference_type(function, false)
    }

    /// A reference's published type: its reflective `KFunctionN<..>`, unless `keep_shape`.
    fn reference_type(
        &self,
        function: Ty,
        keep_shape: bool,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let reflective = self.table.libraries.function_reference_type(function);
        let published = reflective.filter(|_| !keep_shape).unwrap_or(function);
        crate::fir::ResolvedTy::new(published).map_err(|_| Self::failure())
    }

    /// Select, against the expected function type, the extension among `candidates` that a reference
    /// on `receiver` names, through the same extension-reference selection as checked bodies. Each
    /// extension's inferred result is demanded first; it can legitimately depend on other
    /// declarations. No applicable or several equally specific extensions fail.
    pub(super) fn select_extension_reference_shape(
        &self,
        scope: crate::fir::SignatureScope,
        mut candidates: Vec<crate::libraries::FunctionInfo>,
        receiver: crate::fir::ResolvedTy,
        unbound: bool,
        expected: reference_selection::InstanceReferenceExpectation<'_>,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let reference_selection::InstanceReferenceExpectation {
            shape: expected,
            integer_literal_bounds,
            ..
        } = expected;
        candidates.retain(|candidate| candidate.kind == crate::libraries::FnKind::Extension);
        for candidate in &mut candidates {
            if let Some(signature) =
                self.demanded_source_signature(candidate.stable_declaration, demand)?
            {
                let result = signature.result.get();
                match candidate.generic_sig.as_mut() {
                    Some(generic) => generic.ret = result,
                    None => candidate.callable.ret = result,
                }
            }
        }
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let rules = SignatureReferenceRules {
            oracle: crate::symbol_resolver::SourceOracle(&source),
            context: crate::assignable::TyCtx::new(),
            binds_reference_contexts: self.headers.scopes.binds_reference_contexts(scope.source),
            integer_literal_bounds,
        };
        let ExtensionReferenceChoice::Selected(selected) = select_extension_reference(
            &source,
            &candidates,
            receiver.get(),
            unbound,
            Some(expected),
            self.table.reference(),
            &rules,
        ) else {
            return Err(Self::failure());
        };
        let (function, plan, _) = *selected;
        let mut parameters = function.semantic_params().into_owned();
        if unbound {
            let context_count = function.context_count.min(parameters.len());
            parameters.insert(context_count, receiver.get());
        }
        let shape = reference_selection::realize_expected_shape(
            expected,
            &parameters,
            function.callable.ret,
            &plan,
        );
        crate::fir::ResolvedTy::new(shape).map_err(|_| Self::failure())
    }

    /// Select, against the expected function type, the receiver-less function a callable reference
    /// names among a caller-collected receiver-less candidate family, each with its finalized
    /// signature. More than one distinct applicable shape is a failure.
    pub(super) fn select_receiverless_function_reference(
        &self,
        scope: crate::fir::SignatureScope,
        candidates: Vec<crate::libraries::FunctionInfo>,
        expected: &'static crate::types::FnSig,
        integer_literal_bounds: &crate::fir::IntegerLiteralBounds,
        keep_shape: bool,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let selected = self.applicable_receiverless_reference_types(
            scope,
            candidates,
            expected,
            integer_literal_bounds,
            demand,
        )?;
        let [selected] = selected.as_slice() else {
            return Err(Self::failure());
        };
        self.reference_type(*selected, keep_shape)
    }

    /// Function types of the receiver-less candidates applicable to `expected`, one entry per
    /// distinct shape. Zero and several are both results; the caller decides which is an error.
    pub(super) fn applicable_receiverless_reference_types(
        &self,
        scope: crate::fir::SignatureScope,
        candidates: Vec<crate::libraries::FunctionInfo>,
        expected: &'static crate::types::FnSig,
        integer_literal_bounds: &crate::fir::IntegerLiteralBounds,
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<Vec<Ty>, crate::fir::DiagnosticId> {
        let mut candidates_with_finalized_signatures = Vec::with_capacity(candidates.len());
        for mut candidate in candidates {
            let signature =
                match self.demanded_source_signature(candidate.stable_declaration, demand)? {
                    Some(signature) => Some(signature),
                    None => self.demanded_member_signature(candidate.stable_declaration, demand)?,
                };
            if let Some(signature) = signature {
                let parameters = signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let result = signature.result.get();
                if let Some(generic) = candidate.generic_sig.as_mut() {
                    generic.params = parameters;
                    generic.ret = result;
                } else {
                    candidate.callable.params = parameters;
                    candidate.callable.ret = result;
                }
            }
            candidates_with_finalized_signatures.push(candidate);
        }
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let oracle = crate::symbol_resolver::SourceOracle(&source);
        let context = crate::assignable::TyCtx::new();
        let binds_contexts = self.headers.scopes.binds_reference_contexts(scope.source);
        let subtype = |a, b| crate::assignable::is_subtype(&context, &oracle, a, b);
        let selected = candidates_with_finalized_signatures
            .into_iter()
            .filter(|candidate| !candidate.callable.suspend || expected.suspend)
            .filter_map(|mut candidate| {
                let bound_contexts = candidate.context_count * usize::from(binds_contexts);
                let specialized = reference_selection::specialize_candidate(
                    reference_selection::ReferenceSource::new(&source, self.table.reference()),
                    &mut candidate,
                    bound_contexts,
                    None,
                    Some(&expected.params),
                    Some(expected.ret),
                    subtype,
                );
                if specialized != reference_selection::CallableRefSpecialization::Specialized {
                    return None;
                }
                reference_selection::parameter_plan_with_bounds(
                    &candidate.callable.params,
                    &candidate.call_sig,
                    bound_contexts,
                    &expected.params,
                    integer_literal_bounds,
                    subtype,
                )?;
                if !reference_selection::is_compatible(
                    &expected.params,
                    candidate.callable.ret,
                    candidate.callable.suspend,
                    expected,
                    true,
                    subtype,
                ) {
                    return None;
                }
                let mut parameters = expected.params.clone();
                for (parameter, declared) in parameters.iter_mut().zip(&candidate.callable.params) {
                    if parameter.non_null().is_ty_param() {
                        *parameter = *declared;
                    }
                }
                let result = if expected.ret.non_null().is_ty_param() {
                    candidate.callable.ret
                } else {
                    expected.ret
                };
                Some((
                    crate::symbol_resolver::scope_level(&candidate),
                    expected.with_components(parameters, result),
                ))
            })
            .collect::<Vec<_>>();
        Ok(crate::symbol_resolver::nearest_level_distinct(selected))
    }

    pub(super) fn applied_source_alias_expansion(
        &self,
        scope: crate::fir::SignatureScope,
        spelling: &str,
        explicit_type_arguments: &[Ty],
    ) -> Option<AppliedSourceAlias> {
        let (identity, formals, expansion) =
            self.signature_source_alias_expansion(scope, spelling)?;
        AppliedSourceAlias::apply(identity, formals, expansion, explicit_type_arguments)
    }

    /// The result of a construction its spelling named: through a typealias, the alias applies to
    /// the constructed type and its abbreviation is recorded on `origin`; otherwise the constructed
    /// type stands as it is.
    pub(super) fn named_construction_result(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        alias: Option<AppliedSourceAlias>,
        constructed: Ty,
        argument: Option<Ty>,
        expected: Option<crate::fir::ResolvedTy>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let Some(alias) = alias else {
            return crate::fir::ResolvedTy::new(constructed).map_err(|_| Self::failure());
        };
        let result = self.record_alias_constructor_result(
            origin,
            self.apply_source_alias_constructor_result(
                scope,
                &alias,
                constructed,
                argument,
                expected.map(crate::fir::ResolvedTy::get),
            ),
        )?;
        if alias.explicit_arguments.is_empty() {
            self.selected_calls.record_inferred_abbreviation(
                origin,
                crate::resolve::selected_result_aliases::InferredAbbreviation {
                    formals: alias.formals.into_boxed_slice(),
                    expansion: alias.expansion,
                },
            );
        }
        Ok(result)
    }

    /// The type a constructor call through `alias` produces, with the abbreviation it carries:
    /// the alias applied to the arguments this call fixed for its formals.
    pub(super) fn apply_source_alias_constructor_result(
        &self,
        scope: crate::fir::SignatureScope,
        alias: &AppliedSourceAlias,
        underlying_result: Ty,
        argument: Option<Ty>,
        expected: Option<Ty>,
    ) -> Option<(
        crate::fir::ResolvedTy,
        Option<crate::fir::ResolvedTypeAbbreviation>,
    )> {
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let (result, inferred_arguments) =
            crate::symbol_resolver::selected_constructor::bind_alias_constructor_result(
                &source,
                &alias.formals,
                alias.expansion,
                underlying_result,
                argument,
                expected,
            )?;
        let result = crate::fir::ResolvedTy::new(result).ok()?;
        // Explicit arguments were applied to the expansion already; the call fixed the rest.
        let arguments = if alias.explicit_arguments.is_empty() {
            inferred_arguments
        } else {
            Some(alias.explicit_arguments.clone().into_boxed_slice())
        };
        let abbreviation = arguments.map(|arguments| {
            crate::fir::ResolvedTypeAbbreviation::root(alias.identity, arguments, false)
        });
        Some((result, abbreviation))
    }

    pub(super) fn classifier_constructor_reference(
        &self,
        scope: crate::fir::SignatureScope,
        spelling: &str,
        expected: crate::fir::ResolvedTy,
    ) -> Option<crate::fir::ResolvedTy> {
        let TyKind::Fun(expected_function) = expected.get().non_null().kind() else {
            return None;
        };
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let source = self.source_over(&module);
        let alias = self.applied_source_alias_expansion(scope, spelling, &[]);
        crate::trace_compiler!(
            "signature",
            "classifier constructor reference spelling={spelling} alias={alias:?} expected={:?}",
            expected.get(),
        );
        let (alias_formals, expansion) = match alias {
            Some(alias) => (alias.formals, alias.expansion),
            None => {
                let classifier = self
                    .with_resolver(scope, |resolver| {
                        match resolver.classifier_in_scope(spelling) {
                            crate::symbol_resolver::CandidateSelection::Selected(classifier) => {
                                Some(classifier)
                            }
                            crate::symbol_resolver::CandidateSelection::Ambiguous
                            | crate::symbol_resolver::CandidateSelection::None => None,
                        }
                    })
                    .ok()?;
                let declaration =
                    crate::symbol_source::SymbolSource::classifier(&source, classifier)?;
                let parameters = &declaration.type_parameters;
                let formals = parameters.type_params.clone();
                let arguments = formals
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        let bound = parameters
                            .type_param_bounds
                            .get(index)
                            .filter(|bounds| !bounds.is_empty())
                            .map_or_else(
                                || Ty::nullable(Ty::obj("kotlin/Any")),
                                |bounds| Ty::intersection(bounds),
                            );
                        Ty::ty_param(name, bound)
                    })
                    .collect::<Vec<_>>();
                (formals, Ty::obj_args_name(classifier, &arguments))
            }
        };
        let classifier = expansion.obj_internal()?;
        let oracle = crate::symbol_resolver::SourceOracle(&source);
        let context = crate::assignable::TyCtx::new();
        let assignable =
            |actual, target| crate::assignable::is_assignable(&context, &oracle, actual, target);
        let mut alias_bindings = crate::symbol_resolver::GSigBinds::default();

        let sam = crate::symbol_resolver::semantic_sam_signature(&source, expansion);
        crate::trace_compiler!(
            "signature",
            "classifier constructor reference spelling={spelling} classifier={:?} sam={sam:?}",
            crate::symbol_source::SymbolSource::classifier(&source, classifier).map(|classifier| (
                classifier.sam_eligible,
                classifier.type_params.clone(),
                classifier.member_records().count(),
            )),
        );
        let (mut parameters, call_sig) = if let Some(sam) = sam {
            let [actual] = expected_function.params.as_slice() else {
                return None;
            };
            let declared = Ty::fun_with_shape(
                sam.params,
                sam.ret,
                sam.context_count,
                sam.has_receiver,
                sam.suspend,
            );
            crate::symbol_resolver::unify_ty(declared, *actual, &mut alias_bindings);
            (vec![declared], crate::libraries::CallSig::default())
        } else {
            let arguments = expected_function
                .params
                .iter()
                .copied()
                .map(crate::symbol_resolver::CallArgKind::Typed)
                .collect::<Vec<_>>();
            let selected = self
                .with_resolver(scope, |resolver| {
                    resolver.select_constructor_declaration_with_type_arguments(
                        classifier,
                        &arguments,
                        expansion.type_args(),
                    )
                })
                .ok()?;
            let class_bindings = selected
                .type_parameters
                .type_params
                .iter()
                .map(crate::types::TyParamName::from)
                .zip(expansion.type_args().iter().copied())
                .collect::<crate::symbol_resolver::GSigBinds>();
            let declared = selected
                .declaration
                .generic_sig
                .as_ref()
                .map_or(selected.declaration.params.as_slice(), |signature| {
                    signature.params.as_slice()
                })
                .iter()
                .map(|parameter| {
                    crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &class_bindings)
                })
                .collect::<Vec<_>>();
            (declared, selected.declaration.call_sig.clone())
        };

        // The expected callable inputs are inference evidence before adaptation is judged. This is
        // the same declared-to-actual unification used by ordinary generic callable references; it
        // specializes alias-owned variables so the shared parameter plan compares concrete shapes.
        for (&declared, &actual) in parameters.iter().zip(&expected_function.params) {
            crate::symbol_resolver::unify_ty(declared, actual, &mut alias_bindings);
        }
        for parameter in &mut parameters {
            *parameter = crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &alias_bindings);
        }

        let plan = reference_selection::plain_parameter_plan(
            &parameters,
            &call_sig,
            &expected_function.params,
            assignable,
        )?;
        for (parameter, argument) in plan.iter().enumerate() {
            let declared = *parameters.get(parameter)?;
            match argument {
                AdaptedRefArgument::Value(value) => {
                    crate::symbol_resolver::unify_ty(
                        declared,
                        *expected_function.params.get(*value)?,
                        &mut alias_bindings,
                    );
                }
                AdaptedRefArgument::Vararg {
                    values,
                    whole_array,
                    ..
                } => {
                    let declared = reference_selection::vararg_input_type(declared, *whole_array);
                    for value in values {
                        crate::symbol_resolver::unify_ty(
                            declared,
                            *expected_function.params.get(*value)?,
                            &mut alias_bindings,
                        );
                    }
                }
                AdaptedRefArgument::Context | AdaptedRefArgument::Default => {}
            }
        }
        if !expected_function.ret.is_ty_param() {
            crate::symbol_resolver::unify_ty(expansion, expected_function.ret, &mut alias_bindings);
        }
        crate::trace_compiler!(
            "signature",
            "classifier constructor reference spelling={spelling} parameters={parameters:?} plan={plan:?} bindings={alias_bindings:?}",
        );
        if alias_formals
            .iter()
            .any(|formal| !alias_bindings.contains_key(formal.as_str()))
        {
            return None;
        }
        let result = crate::symbol_resolver::ty_subst_keep_unbound(expansion, &alias_bindings);
        let contextual = reference_selection::realize_expected_shape(
            expected_function,
            &parameters,
            result,
            &plan,
        );
        crate::fir::ResolvedTy::new(contextual).ok()
    }

    /// Whether a reflective property reference exposes a setter. A `var` whose setter the use site
    /// cannot access is a `KProperty`. `receiver` is the bound value's type, or the classifier the
    /// unbound reference is formed on. A top-level reference has no receiver.
    pub(super) fn reflective_property_is_mutable(
        &self,
        scope: crate::fir::SignatureScope,
        setter_present: bool,
        setter_visibility: crate::types::Visibility,
        owner: crate::types::TypeName,
        setter_identity: Option<crate::fir::ExternalCallableId>,
        receiver: Option<Ty>,
    ) -> bool {
        let site = SignatureMemberSite {
            semantics: self,
            scope,
            classes: self.lexical_class_names(scope),
        };
        let mutable = setter_present
            && match receiver {
                Some(receiver) => super::super::access_control::site_receiver_callable_accessible(
                    &site,
                    setter_visibility,
                    owner,
                    receiver,
                    setter_identity,
                ),
                None => super::super::access_control::site_callable_accessible(
                    &site,
                    setter_visibility,
                    owner,
                    setter_identity,
                ),
            };
        crate::trace_compiler!(
            "resolve",
            "property reference mutability owner={} visibility={setter_visibility:?} setter={setter_present} mutable={mutable}",
            owner.render(),
        );
        mutable
    }

    pub(super) fn top_level_property_reference_type(
        &self,
        scope: crate::fir::SignatureScope,
        property: &crate::libraries::PropertyInfo,
        result: Ty,
    ) -> Option<Ty> {
        self.table.libraries.property_reference_type(
            0,
            self.reflective_property_is_mutable(
                scope,
                property.setter.is_some(),
                property.setter_visibility,
                property.owner,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity),
                None,
            ),
            &[result],
        )
    }

    pub(super) fn member_property_reference_type(
        &self,
        scope: crate::fir::SignatureScope,
        unbound: bool,
        property: &crate::symbol_resolver::ResolvedPropertyRef,
        receiver: Ty,
        arguments: &[Ty],
    ) -> Option<Ty> {
        self.table.libraries.property_reference_type(
            usize::from(unbound),
            self.reflective_property_is_mutable(
                scope,
                property.setter.is_some(),
                property.setter_visibility,
                property.getter.owner,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity),
                Some(receiver),
            ),
            arguments,
        )
    }
}

struct SignatureMemberSite<'site, 'data> {
    semantics: &'site ProductionSignatureSemantics<'data>,
    scope: crate::fir::SignatureScope,
    classes: Vec<crate::types::TypeName>,
}

impl super::super::access_control::SourceMemberSite for SignatureMemberSite<'_, '_> {
    fn visibility_suppressed(&self) -> bool {
        self.semantics.scope_suppresses_visibility(self.scope)
    }

    fn source_package(&self) -> Option<crate::types::TypeName> {
        self.semantics
            .headers
            .sources
            .get(self.scope.source)
            .map(|file| file.package)
    }

    fn module_owns(&self, owner: crate::types::TypeName) -> bool {
        let module = crate::module_symbols::ModuleSymbols::for_file(
            self.semantics.table,
            self.scope.source.raw(),
        );
        super::super::access_control::module_declares_classifier(&module, owner)
    }

    fn internal_friend(
        &self,
        owner: crate::types::TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        self.semantics
            .table
            .libraries
            .dependency_access_policy()
            .internal_callable_accessible_in(Some(self.scope.source.raw()), callable, owner)
    }

    fn access_classes(&self) -> Vec<crate::types::TypeName> {
        self.classes.clone()
    }

    fn protected_classes(&self) -> Vec<crate::types::TypeName> {
        self.classes.clone()
    }

    fn companion_of(&self, enclosing: crate::types::TypeName) -> Option<crate::types::TypeName> {
        self.semantics
            .table
            .class_by_type_name(enclosing)
            .and_then(|class| class.companion_internal)
    }

    fn is_subtype(
        &self,
        subclass: crate::types::TypeName,
        superclass: crate::types::TypeName,
    ) -> bool {
        self.with_oracle(|oracle| {
            crate::assignable::is_subtype(
                &crate::assignable::TyCtx::new(),
                oracle,
                Ty::obj_name(subclass),
                Ty::obj_name(superclass),
            )
        })
    }

    fn receiver_assignable(&self, receiver: Ty, access_classifier: crate::types::TypeName) -> bool {
        self.with_oracle(|oracle| {
            crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                oracle,
                receiver,
                Ty::obj_name(access_classifier),
            )
        })
    }
}

impl SignatureMemberSite<'_, '_> {
    fn with_oracle<T>(&self, body: impl FnOnce(&dyn crate::assignable::TypeOracle) -> T) -> T {
        let module = crate::module_symbols::ModuleSymbols::for_file(
            self.semantics.table,
            self.scope.source.raw(),
        );
        let source = crate::symbol_source::CompositeSource::new(vec![
            &module as &dyn crate::symbol_source::SymbolSource,
            &*self.semantics.table.libraries as &dyn crate::symbol_source::SymbolSource,
        ]);
        let oracle = crate::symbol_resolver::SourceOracle(&source);
        body(&oracle)
    }
}

/// A typealias a call spelling names, applied to the call's explicit type arguments: its
/// qualified identity, its formals, and its expansion with any omitted formals still open.
#[derive(Debug)]
pub(super) struct AppliedSourceAlias {
    pub(super) identity: crate::types::TypeName,
    pub(super) formals: Vec<String>,
    pub(super) expansion: Ty,
    /// The call's explicit type arguments, already applied to `expansion`; empty when omitted.
    explicit_arguments: Vec<Ty>,
}

impl AppliedSourceAlias {
    /// The type arguments the expansion gives its classifier. One that still mentions an alias
    /// formal is left to this call, which `Ty::Error` states as an `_` placeholder does.
    pub(super) fn constructor_type_arguments(&self) -> Vec<Ty> {
        let formals = crate::types::TyParamName::all(&self.formals);
        self.expansion
            .type_args()
            .iter()
            .map(|&argument| {
                let bound = formals.iter().map(|&formal| (formal, Ty::Unit)).collect();
                match crate::types::ty_subst_formals(argument, &formals, &bound) == argument {
                    true => argument,
                    false => Ty::Error,
                }
            })
            .collect()
    }

    /// The alias a scope-tower selection carried, applied to the call's explicit type arguments.
    pub(super) fn selected(
        alias: Option<&crate::libraries::AliasExpansion>,
        explicit_type_arguments: &[Ty],
    ) -> Option<Self> {
        let alias = alias?;
        Self::apply(
            alias.identity,
            alias.formals.clone(),
            alias.expansion,
            explicit_type_arguments,
        )
    }

    fn apply(
        identity: crate::types::TypeName,
        formals: Vec<String>,
        expansion: Ty,
        explicit_type_arguments: &[Ty],
    ) -> Option<Self> {
        if !explicit_type_arguments.is_empty() && explicit_type_arguments.len() != formals.len() {
            return None;
        }
        let bindings = formals
            .iter()
            .map(crate::types::TyParamName::from)
            .zip(explicit_type_arguments.iter().copied())
            .collect::<crate::symbol_resolver::GSigBinds>();
        Some(Self {
            identity,
            expansion: crate::symbol_resolver::ty_subst_keep_unbound(expansion, &bindings),
            explicit_arguments: explicit_type_arguments.to_vec(),
            formals,
        })
    }
}

impl ProductionSignatureSemantics<'_> {
    /// Publish a constructor call through a typealias: its type, with the abbreviation recorded
    /// for the call so an inferred declaration result can carry it.
    pub(super) fn record_alias_constructor_result(
        &self,
        origin: crate::fir::OriginId,
        applied: Option<(
            crate::fir::ResolvedTy,
            Option<crate::fir::ResolvedTypeAbbreviation>,
        )>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let (result, abbreviation) = applied.ok_or_else(Self::failure)?;
        if let Some(abbreviation) = abbreviation {
            self.selected_calls
                .record_abbreviation(origin, abbreviation);
        }
        Ok(result)
    }

    pub(super) fn with_scope_subtype<R>(
        &self,
        scope: crate::fir::SignatureScope,
        f: impl FnOnce(&mut dyn FnMut(Ty, Ty) -> bool) -> R,
    ) -> R {
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let (source, context) = (self.source_over(&module), crate::assignable::TyCtx::new());
        let oracle = crate::symbol_resolver::SourceOracle(&source);
        f(&mut |actual, target| crate::assignable::is_subtype(&context, &oracle, actual, target))
    }

    pub(super) fn contextual_callable_reference_type(
        &self,
        scope: crate::fir::SignatureScope,
        natural_parameters: &[Ty],
        result: Ty,
        expected: Option<crate::fir::ResolvedTy>,
        reject_incompatible: bool,
    ) -> Result<Option<crate::fir::ResolvedTy>, crate::fir::DiagnosticId> {
        let Some(expected) = expected else {
            return Ok(None);
        };
        let incompatible = if reject_incompatible {
            Err(Self::failure())
        } else {
            Ok(None)
        };
        let TyKind::Fun(expected) = expected.get().non_null().kind() else {
            return incompatible;
        };
        if !self.with_scope_subtype(scope, |subtype| {
            reference_selection::is_compatible(
                natural_parameters,
                result,
                false,
                expected,
                true,
                subtype,
            )
        }) {
            return incompatible;
        }
        let plan: Vec<_> = (0..natural_parameters.len())
            .map(AdaptedRefArgument::Value)
            .collect();
        let contextual = reference_selection::realize_expected_shape(
            expected,
            natural_parameters,
            result,
            &plan,
        );
        Self::resolved(contextual).map(Some)
    }
}

/// The signature graph's assignability oracle, the relation checked bodies use. Its candidates are already filtered for access, and it
/// holds no postponed-call evidence beyond the expected shape.
struct SignatureReferenceRules<'s> {
    oracle: crate::symbol_resolver::SourceOracle<'s>,
    context: crate::assignable::TyCtx,
    binds_reference_contexts: bool,
    integer_literal_bounds: &'s crate::fir::IntegerLiteralBounds,
}

impl ExtensionReferenceRules for SignatureReferenceRules<'_> {
    fn bound_admits(&self, actual: Ty, bound: Ty) -> bool {
        self.assignable(actual, bound)
    }

    fn assignable(&self, actual: Ty, target: Ty) -> bool {
        crate::assignable::is_assignable(&self.context, &self.oracle, actual, target)
    }

    fn accessible(&self, _function: &crate::libraries::FunctionInfo) -> bool {
        true
    }

    fn input_fits(&self, expected: Ty, target: Ty) -> bool {
        reference_selection::input_parameter_fits_with_bounds(
            expected,
            target,
            self.integer_literal_bounds,
            |actual, target| self.assignable(actual, target),
        )
    }

    fn binds_reference_contexts(&self) -> bool {
        self.binds_reference_contexts
    }

    fn at_least_as_specific(&self, left: &[Ty], right: &[Ty]) -> bool {
        left.len() == right.len()
            && left.iter().zip(right).all(|(left, right)| {
                crate::assignable::is_subtype(&self.context, &self.oracle, *left, *right)
            })
    }
}
