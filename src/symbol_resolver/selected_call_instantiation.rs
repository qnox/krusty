//! Instantiating ONE selected callable against the call that chose it.
//!
//! Selection answers WHICH callable wins. This module answers what that callable then IS at this
//! call site: the parameter vector its arguments are checked against, the result type, and the
//! applied receiver the recorded target carries. They come from a single binding set on purpose —
//! if the parameters were instantiated separately from the result, a formal shared between them
//! could be bound one way for the argument expectations and another for the recorded call.
//!
//! The call's EXPECTED RESULT participates here for that reason: it is an inference input beside the
//! receiver and the arguments, seeded first so the receiver still fixes whatever it leaves open.
//!
//! Extracted from the resolver root, which is migration debt that may not grow.

use super::overload_selection::select_separately_mapped_receiver_overload;
use super::*;
use crate::types::TyKind;

/// Materialize the default-argument bridge attached to the already-selected declaration. The bridge
/// is realization data only: semantic parameters, generic signature, visibility, and overload identity
/// remain those of `base`; no synthetic name is re-entered into resolution.
pub(crate) fn selected_default_callable(base: &FunctionInfo) -> Option<LibraryCallable> {
    let Some(realization) = base.callable.default_realization.as_deref() else {
        crate::trace_compiler!(
            "default_semantics",
            "selected callable has no default realization: {}.{}{}",
            base.callable.owner.render(),
            base.callable.name,
            base.callable.descriptor,
        );
        return None;
    };
    let mut callable = base.callable.clone();
    callable.owner = realization.owner;
    callable.physical_name = (realization.name != callable.name).then(|| realization.name.clone());
    callable.descriptor = realization.descriptor.clone();
    callable.physical_params = realization.real_params.clone();
    callable.physical_ret = realization.ret;
    callable.suspend = realization.suspend;
    callable.default_call = true;
    Some(callable)
}

/// The selected declaration itself, when it fills its own omitted defaults: the call keeps its
/// identity and the target realizes the omission. An inline declaration with a legal call keeps
/// it too; a call site may still expand its body, and only a declaration without a legal call
/// (`@InlineOnly`, reified) must be spliced.
pub(crate) fn declaration_default_callable(base: &FunctionInfo) -> Option<LibraryCallable> {
    if !base.callable.defaults_from_declaration || base.flags.inline.must_inline() {
        return None;
    }
    let mut callable = base.callable.clone();
    callable.default_call = true;
    Some(callable)
}

impl<'a> SymbolResolver<'a> {
    /// Let a lambda's checked result decide applicability, as `+EagerLambdaAnalysis` does.
    pub(crate) fn with_eager_lambda_results(mut self, eager: bool) -> Self {
        self.eager_lambda_results = eager;
        self
    }

    /// Both language features a header file's signature solving consults: eager lambda results and
    /// nameable companion extensions.
    pub(crate) fn with_file_features(self, eager_lambda: bool, companion_extensions: bool) -> Self {
        self.with_eager_lambda_results(eager_lambda)
            .with_companion_extensions(companion_extensions)
    }

    /// Let the calling file name written companion extensions, as `+CompanionExtensions` does.
    pub(crate) fn with_companion_extensions(mut self, enabled: bool) -> Self {
        self.companion_extensions = enabled;
        self
    }

    /// Tracking form used by synthesized language conventions. It preserves ambiguity and the exact
    /// specialized return beside the selected declaration so the checker can commit one target and
    /// lowering never has to repeat receiver or overload resolution.
    pub(crate) fn select_receiver_function_with_params_tracking(
        &self,
        receiver: Ty,
        name: &str,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        callables: &Callables,
        expected_result: Option<Ty>,
    ) -> CandidateSelection<(FunctionInfo, Vec<Ty>, Ty)> {
        match self.select_receiver_function_with_applied_receiver_tracking(
            receiver,
            name,
            arguments,
            type_args,
            callables,
            expected_result,
        ) {
            ReceiverFunctionSelection::Selected(selected) => {
                CandidateSelection::Selected((*selected.function, selected.params, selected.ret))
            }
            ReceiverFunctionSelection::None => CandidateSelection::None,
            ReceiverFunctionSelection::Ambiguous(_) => CandidateSelection::Ambiguous,
        }
    }

    /// The parameter shapes a nested generic call is typed against. An unbound callee-owned bare
    /// type-parameter formal (`destination: C` with `C : MutableCollection<in T>`, possibly nullable
    /// or multi-hop bounded) shapes it through the formal's bound under the solved bindings
    /// (`MutableCollection<in String>` once the receiver fixed `T`); the formal is then solved to
    /// the nested call's result. Caller-owned type parameters substituted via `selected.bindings`
    /// remain untouched.
    pub(crate) fn nested_call_expectations(&self, selected: &SelectedReceiverFunction) -> Vec<Ty> {
        let semantic = selected.function.semantic_signature();
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        selected
            .params
            .iter()
            .map(|parameter| {
                let mut current = *parameter;
                for _ in 0..semantic.formals.len() {
                    let TyKind::TyParam(name, inline_bound) = current.non_null().kind() else {
                        break;
                    };
                    let formal_index = semantic.formals.iter().position(|formal| *formal == name);
                    let unbound_callee_formal =
                        !selected.bindings.contains_key(name.as_str()) && formal_index.is_some();
                    if !unbound_callee_formal {
                        break;
                    }
                    let bound = (inline_bound != any_nullable)
                        .then_some(inline_bound)
                        .or_else(|| {
                            formal_index
                                .and_then(|index| semantic.formal_bounds.get(index))
                                .and_then(|bounds| bounds.first().copied())
                                .filter(|&bound| bound != any_nullable)
                        });
                    let Some(bound) = bound else {
                        break;
                    };
                    let next = instantiate_slot(
                        &self.src,
                        Some(&semantic),
                        bound,
                        &selected.bindings,
                        TypePosition::In,
                        UnboundSpecialization::Preserve,
                    );
                    let next = current.rewrap_nullability(next);
                    if next == current {
                        break;
                    }
                    current = next;
                }
                current
            })
            .collect()
    }

    /// Delegate conventions additionally need the receiver application inferred by their ordinary
    /// value arguments. For example, `D("K")` may initially have the raw type `D<>`, while
    /// `getValue(thisRef: R, ...)` fixes the owning `D<R>` to `D<String>`. Keep that application
    /// beside the selected declaration so the delegate initializer can be checked authoritatively
    /// against it; FIR must never reconstruct the inference.
    pub(crate) fn select_receiver_function_with_applied_receiver_tracking(
        &self,
        receiver: Ty,
        name: &str,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        callables: &Callables,
        expected_result: Option<Ty>,
    ) -> ReceiverFunctionSelection {
        // The selected declaration is applied to its own arguments, in its parameter order.
        let (selection, args) = match arguments {
            FamilyArguments::Shared(args) => (
                select_receiver_overload_from_functions_tracking(
                    self.lib,
                    OverloadCall {
                        recv: receiver,
                        name,
                        args,
                        type_args,
                        indexed: IndexedConvention::Ordinary,
                    },
                    self.ext_ctx(),
                    callables.functions(),
                ),
                args,
            ),
            FamilyArguments::PerCandidate { calls, source } => {
                let functions = callables.functions();
                let selection = select_separately_mapped_receiver_overload(
                    self.lib,
                    receiver,
                    calls,
                    source,
                    type_args,
                    self.ext_ctx(),
                    functions,
                );
                let args = match &selection {
                    CandidateSelectionWithTies::Selected(index) => calls[*index].args.as_slice(),
                    _ => source,
                };
                (selection.map(|index| functions[index].clone()), args)
            }
        };
        let selected = match selection {
            CandidateSelectionWithTies::Selected(selected) => selected,
            CandidateSelectionWithTies::None => return ReceiverFunctionSelection::None,
            CandidateSelectionWithTies::Ambiguous(candidates) => {
                return ReceiverFunctionSelection::Ambiguous(candidates)
            }
        };
        let binding_receiver = selected
            .semantic_receiver()
            .and_then(|declared| {
                self.receiver_mro(receiver)
                    .binding_receiver(&self.src, declared)
            })
            .unwrap_or(receiver);
        let semantic = selected.semantic_signature();
        let mut bindings = seeded_gsig_binds(&semantic, type_args);
        // The call's EXPECTED RESULT is an inference input beside the receiver and the arguments.
        // It is seeded into THIS binding set — the one that produces the parameter vector, the
        // result type and the recorded target together — so the call stays one coherent decision. A
        // formal shared between the result and the operands cannot then be bound one way for the
        // argument expectations and another way for the recorded result.
        //
        // Seeded FIRST: the receiver still fixes whatever the expectation leaves open, and an
        // explicit type argument (already in `bindings`) still wins. An ARGUMENT still cannot widen
        // a receiver-fixed formal — that rule is below and unchanged.
        if let Some(expected) = expected_result {
            if let Some(inferred) = infer_generic_return_bindings_from_symbols(
                &self.src,
                &semantic,
                expected,
                |actual, bound| resolution_subtype(&self.src, actual, bound),
            ) {
                merge_generic_upper_bindings(
                    &semantic,
                    type_args,
                    &mut bindings,
                    inferred,
                    |actual, bound| resolution_subtype(&self.src, actual, bound),
                );
            }
        }
        if let Some(declared_receiver) = semantic.receiver {
            unify_ty_from_symbols(
                &self.src,
                declared_receiver,
                binding_receiver,
                &mut bindings,
            );
            // A caller-owned symbolic receiver is a real binding fact. Extension result
            // specialization used to preserve it in a second, return-only binder; retain it in
            // the one call-site binding set instead.
            preserve_receiver_identity_bindings(declared_receiver, binding_receiver, &mut bindings);
        }
        let receiver_bindings = bindings.clone();
        let value_params = &semantic.params[selected.context_count.min(semantic.params.len())..];
        // Selection and application consume the same whole-call constraint owner. In particular,
        // a SAM input contributes an upper constraint that must remain separate until every later
        // argument has contributed its lower evidence; publishing that upper early into GSigBinds
        // makes argument order decide the result (`Sink<T>, T` widened `String` back to `Any`).
        let argument_bindings = infer_generic_call_bindings_from_symbols(
            &self.src,
            &semantic,
            value_params.iter().zip(args).enumerate().filter_map(
                |(index, (&parameter, argument))| {
                    let parameter_index = selected.context_count + index;
                    (selected
                        .call_sig
                        .parameter_contributes_to_inference(parameter_index)
                        // A nested generic call reaches here as a provisional, which is normally
                        // not evidence. It IS evidence when its own inputs fix its result.
                        && (argument.contributes_type_to_inference()
                            || argument.result_is_input_constrained()))
                    .then(|| {
                        (
                            parameter_index,
                            argument.inference_type(&self.src, parameter),
                            argument.is_spread(),
                        )
                    })
                },
            ),
            selected.call_sig.vararg_index,
        );
        let owner_argument_bindings = argument_bindings.clone();
        merge_call_argument_bindings(
            &self.src,
            &semantic,
            type_args,
            &receiver_bindings,
            &mut bindings,
            argument_bindings,
        );
        // A raw owning classifier has no receiver arguments to seed its declaration parameters.
        // They are nevertheless ordinary inference variables when a convention parameter mentions
        // them (`D<in R>.getValue(thisRef: R, ...)`). Method generic signatures intentionally list
        // only method-owned formals, so retain the argument constraints for the owner's distinct
        // stable formals here.
        if let TyKind::Obj(owner, arguments) = receiver.non_null().kind() {
            if arguments.is_empty() {
                if let Some(classifier) = self.src.classifier(owner) {
                    for formal in &classifier.type_params {
                        if let Some(inferred) =
                            owner_argument_bindings.get(formal.as_str()).copied()
                        {
                            bindings
                                .entry(crate::types::TyParamName::new(formal))
                                .or_insert(inferred);
                        }
                    }
                }
            }
        }
        if selected.is_extension() || expected_result.is_some() {
            complete_bottom_constraint_bindings(&semantic, &mut bindings, type_args.len());
        }
        crate::trace_compiler!(
            "fir",
            "receiver call application receiver={receiver:?} name={name} semantic={semantic:?} bindings={bindings:?}",
        );
        let params = value_params
            .iter()
            .map(|parameter| {
                instantiate_slot(
                    &self.src,
                    Some(&semantic),
                    *parameter,
                    &bindings,
                    TypePosition::In,
                    UnboundSpecialization::Preserve,
                )
            })
            .collect::<Vec<_>>();
        let applied_receiver = match receiver.non_null().kind() {
            TyKind::Obj(owner, arguments) => self
                .src
                .classifier(owner)
                .and_then(|classifier| {
                    let applied = if arguments.len() == classifier.type_params.len() {
                        arguments
                            .iter()
                            .map(|argument| ty_subst_keep_unbound(*argument, &bindings))
                            .collect::<Vec<_>>()
                    } else if arguments.is_empty() {
                        classifier
                            .type_params
                            .iter()
                            .map(|formal| bindings.get(formal.as_str()).copied())
                            .collect::<Option<Vec<_>>>()?
                    } else {
                        return None;
                    };
                    Some(Ty::obj_args_name(owner, &applied))
                })
                .unwrap_or(receiver),
            _ => receiver,
        };
        let ret = if selected.is_extension() {
            let inferred =
                specialize_final_signature_output_type(&self.src, semantic.ret, &bindings);
            specialized_extension_return(self.lib, &selected, inferred)
        } else {
            let provider = resolved_member_from_info_tracking(
                self.lib,
                &self.src,
                receiver,
                args,
                type_args,
                selected.clone(),
            )
            .0
            .ret;
            let inferred = if expected_result.is_some() {
                specialize_final_signature_output_type(&self.src, semantic.ret, &bindings)
            } else {
                instantiate_slot(
                    &self.src,
                    Some(&semantic),
                    semantic.ret,
                    &bindings,
                    TypePosition::Out,
                    UnboundSpecialization::Preserve,
                )
            };
            merge_specialized_return(provider, inferred)
        };
        ReceiverFunctionSelection::Selected(SelectedReceiverFunction {
            function: Box::new(selected),
            params,
            ret,
            applied_receiver,
            bindings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{
        Callables, FnKind, GenericReturnPolicy, GenericSig, LibraryCallable, LibraryType,
        ResolvedSymbols,
    };
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, TyParamName, TypeParameters, TypeVariance};

    struct ExpectationSource {
        classifiers: Vec<(TypeName, std::sync::Arc<LibraryType>)>,
    }

    impl crate::libraries::SemanticPlatform for ExpectationSource {}

    impl SymbolSource for ExpectationSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let identity = namespace.existing_classifier(name);
            let classifier = identity.and_then(|identity| {
                self.classifiers
                    .iter()
                    .find(|(candidate, _)| *candidate == identity)
                    .map(|(_, declaration)| declaration.clone())
            });
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: Callables::None,
                builtin_classifier: false,
                classifier_name: classifier.as_ref().and(identity),
                classifier_declaration: classifier
                    .as_ref()
                    .and(identity)
                    .map(crate::libraries::ClassifierDeclaration::Ordinary),
                classifier,
                callables: Callables::None,
                importable_declaration: false,
            })
        }
    }

    fn selected_call_with_generic_sig(
        generic_sig: GenericSig,
        params: Vec<Ty>,
        bindings: &[(&str, Ty)],
    ) -> SelectedReceiverFunction {
        let mut info = FunctionInfo::plain(
            FnKind::Extension,
            Some(generic_sig.receiver.unwrap_or(Ty::obj("kotlin/Any"))),
            LibraryCallable::library("test/Kt", "call", vec![], Ty::Unit, Ty::Unit, "()V"),
        );
        info.generic_sig = Some(generic_sig);
        let mut map = GSigBinds::default();
        for &(formal, ty) in bindings {
            map.insert(TyParamName::new(formal), ty);
        }
        SelectedReceiverFunction {
            function: Box::new(info),
            params,
            ret: Ty::Unit,
            applied_receiver: Ty::obj("kotlin/Any"),
            bindings: map,
        }
    }

    #[test]
    fn nested_call_expectations_preserve_caller_owned_bounded_formals() {
        let source = ExpectationSource {
            classifiers: Vec::new(),
        };
        let resolver = SymbolResolver::new(&source);
        let collection_string = Ty::obj_args("kotlin/collections/MutableCollection", &[Ty::String]);
        let caller_a = Ty::ty_param("A", collection_string);
        let caller_shadowed_t = Ty::ty_param("T", collection_string);
        let any_obj = Ty::obj("kotlin/Any");
        let sig = GenericSig {
            formals: vec![TyParamName::new("T")],
            formal_bounds: vec![Vec::new()],
            receiver: Some(Ty::obj_args("test/Holder", &[Ty::ty_param("T", any_obj)])),
            params: vec![Ty::ty_param("T", any_obj)],
            ret: Ty::ty_param("T", any_obj),
            return_policy: GenericReturnPolicy::Exact,
        };

        let distinct = resolver.nested_call_expectations(&selected_call_with_generic_sig(
            sig.clone(),
            vec![caller_a],
            &[("T", caller_a)],
        ));
        assert_eq!(distinct, vec![caller_a]);

        let shadowed = resolver.nested_call_expectations(&selected_call_with_generic_sig(
            sig,
            vec![caller_shadowed_t],
            &[("T", caller_shadowed_t)],
        ));
        assert_eq!(shadowed, vec![caller_shadowed_t]);
    }

    #[test]
    fn nested_call_expectations_unwrap_nullable_multihop_and_stop_on_cycles() {
        let source = ExpectationSource {
            classifiers: Vec::new(),
        };
        let resolver = SymbolResolver::new(&source);
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let collection_in_t = Ty::obj_args(
            "kotlin/collections/MutableCollection",
            &[Ty::in_projection(Ty::ty_param("T", any_nullable))],
        );
        let collection_in_string = Ty::obj_args(
            "kotlin/collections/MutableCollection",
            &[Ty::in_projection(Ty::String)],
        );
        let formal_d_placeholder = Ty::ty_param("D", any_nullable);
        let formal_c = Ty::ty_param("C", formal_d_placeholder);
        let chained_sig = GenericSig {
            formals: vec![
                TyParamName::new("T"),
                TyParamName::new("D"),
                TyParamName::new("C"),
            ],
            formal_bounds: vec![vec![], vec![collection_in_t], vec![formal_d_placeholder]],
            receiver: Some(Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::ty_param("T", any_nullable)],
            )),
            params: vec![Ty::nullable(formal_c)],
            ret: Ty::nullable(formal_c),
            return_policy: GenericReturnPolicy::Exact,
        };
        let nullable_multihop = resolver.nested_call_expectations(&selected_call_with_generic_sig(
            chained_sig,
            vec![Ty::nullable(formal_c)],
            &[("T", Ty::String)],
        ));
        assert_eq!(nullable_multihop, vec![Ty::nullable(collection_in_string)]);

        let cyclic_d = Ty::ty_param("D", Ty::ty_param("C", any_nullable));
        let cyclic_c = Ty::ty_param("C", cyclic_d);
        let cyclic_sig = GenericSig {
            formals: vec![TyParamName::new("C"), TyParamName::new("D")],
            formal_bounds: vec![vec![cyclic_d], vec![cyclic_c]],
            receiver: None,
            params: vec![cyclic_c],
            ret: Ty::Unit,
            return_policy: GenericReturnPolicy::Exact,
        };
        let cyclic = resolver.nested_call_expectations(&selected_call_with_generic_sig(
            cyclic_sig,
            vec![cyclic_c],
            &[],
        ));
        assert_eq!(cyclic.len(), 1);
        assert!(matches!(
            cyclic[0].kind(),
            TyKind::TyParam(name, _) if name == "C"
        ));
    }

    #[test]
    fn function1_bounded_formal_normalizes_for_lambda_and_nested_generic_return() {
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let function1_type = LibraryType {
            supertypes: vec![type_name("kotlin/Function")].into(),
            callable_signature: Some(Ty::fun(
                vec![Ty::ty_param("P1", any_nullable)],
                Ty::ty_param("R", any_nullable),
            )),
            type_parameters: TypeParameters::new(
                vec!["P1".to_string(), "R".to_string()],
                vec![vec![any_nullable], vec![any_nullable]],
                vec![TypeVariance::In, TypeVariance::Out],
            ),
            ..LibraryType::declaration_header()
        };
        let source = ExpectationSource {
            classifiers: vec![(
                type_name("kotlin/Function1"),
                std::sync::Arc::new(function1_type),
            )],
        };
        let resolver = SymbolResolver::new(&source);
        let bound = Ty::obj_args(
            "kotlin/Function1",
            &[Ty::ty_param("T", any_nullable), Ty::Int],
        );
        let formal_f = Ty::ty_param("F", bound);
        let apply_sig = GenericSig {
            formals: vec![TyParamName::new("T"), TyParamName::new("F")],
            formal_bounds: vec![vec![], vec![bound]],
            receiver: Some(Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::ty_param("T", any_nullable)],
            )),
            params: vec![formal_f],
            ret: Ty::Int,
            return_policy: GenericReturnPolicy::Exact,
        };
        let expectations = resolver.nested_call_expectations(&selected_call_with_generic_sig(
            apply_sig,
            vec![formal_f],
            &[("T", Ty::String)],
        ));
        let expected_nominal = Ty::obj_args("kotlin/Function1", &[Ty::String, Ty::Int]);
        assert_eq!(expectations, vec![expected_nominal]);
        assert_eq!(
            resolver.functional_expectation(expectations[0]),
            Some(Ty::fun(vec![Ty::String], Ty::Int))
        );

        let make_fn_sig = GenericSig {
            formals: vec![TyParamName::new("A")],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: vec![Ty::Int],
            ret: Ty::fun(vec![Ty::ty_param("A", any_nullable)], Ty::Int),
            return_policy: GenericReturnPolicy::Exact,
        };
        let inferred = infer_generic_return_bindings_from_symbols(
            &source,
            &make_fn_sig,
            expectations[0],
            |actual, bound| resolution_subtype(&source, actual, bound),
        )
        .expect("return bindings for makeFn");
        assert_eq!(inferred.get("A").copied(), Some(Ty::String));
    }
}
