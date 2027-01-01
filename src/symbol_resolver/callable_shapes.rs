//! Callable shapes implemented by nominal classifiers.
//!
//! Invocation may derive a function signature through a classifier hierarchy. Declared-type
//! normalization is narrower: only Kotlin's function-type classifier representations become
//! `Ty::Fun`; callable objects keep their nominal member scope.

use super::*;

/// Every exact function signature implemented by an applied classifier. Providers attach symbolic
/// signatures to classifier records; core owns inheritance traversal and substitution. A classifier
/// may implement several unrelated function supertypes, so callers with an expected shape must
/// select from the complete set rather than accepting whichever hierarchy edge is visited first.
pub(crate) fn classifier_callable_signatures(source: &dyn SymbolSource, ty: Ty) -> Vec<Ty> {
    let mut queue = std::collections::VecDeque::from([ty]);
    let mut seen = crate::fx_hash::HashSet::default();
    let mut signatures = Vec::new();
    while let Some(current) = queue.pop_front() {
        if current.non_null().is_fun() {
            let callable = current.non_null();
            if !signatures.contains(&callable) {
                signatures.push(callable);
            }
            continue;
        }
        let Some(internal) = current.kotlin_class_internal() else {
            continue;
        };
        if !seen.insert(internal) {
            continue;
        }
        let Some(classifier) = source.classifier(internal) else {
            continue;
        };
        let bindings = classifier_bindings(&classifier, current);
        for signature in classifier
            .callable_signatures
            .iter()
            .copied()
            .chain(classifier.callable_signature)
        {
            let applied = crate::types::ty_subst_applied_arguments(signature, &bindings);
            crate::trace_compiler!(
                "callable_shape",
                "classifier callable current={current:?} formals={:?} signature={signature:?} bindings={bindings:?} applied={applied:?}",
                classifier.type_params,
            );
            if !signatures.contains(&applied) {
                signatures.push(applied);
            }
        }
        queue.extend(
            direct_supertypes(source, current)
                .into_iter()
                .map(Ty::non_null),
        );
    }
    signatures
}

/// Every function type a value of type `value` implements: its classifier's, and those the bounds
/// of its type parameter carry. `classifier` answers for one classifier type, and `extra_bounds`
/// supplies a type parameter's bounds after its first.
pub(crate) fn value_callable_signatures(
    classifier: &dyn Fn(Ty) -> Vec<Ty>,
    extra_bounds: &dyn Fn(Ty) -> Vec<Ty>,
    value: Ty,
) -> Vec<Ty> {
    let mut functions = classifier(value);
    let mut visited = crate::fx_hash::HashSet::default();
    let mut parameters = vec![value.non_null()];
    while let Some(parameter) = parameters.pop() {
        let Some(name) = parameter.ty_param_name() else {
            continue;
        };
        if !visited.insert(name) {
            continue;
        }
        let mut nested = Vec::new();
        for bound in parameter
            .ty_param_bound()
            .into_iter()
            .chain(extra_bounds(parameter))
        {
            let bound = bound.non_null();
            let callables = match bound.kind() {
                TyKind::Fun(_) => vec![bound],
                TyKind::TyParam(..) | TyKind::Var(..) => {
                    nested.push(bound);
                    Vec::new()
                }
                _ => classifier(bound),
            };
            for callable in callables {
                if !functions.contains(&callable) {
                    functions.push(callable);
                }
            }
        }
        parameters.extend(nested.into_iter().rev());
    }
    functions
}

/// One callable shape for consumers whose declaration is known to represent exactly one function
/// type. Expected-shape consumers must use [`classifier_callable_signatures`] instead.
pub(crate) fn classifier_callable_signature(source: &dyn SymbolSource, ty: Ty) -> Option<Ty> {
    classifier_callable_signatures(source, ty)
        .into_iter()
        .next()
}

/// The callable view of `ty` with `expected`'s arity and suspension. A classifier that implements
/// several function supertypes contributes only that view; views of another shape say nothing
/// about the expectation, and two views of its shape choose neither.
pub(crate) fn classifier_callable_view(
    source: &dyn SymbolSource,
    ty: Ty,
    expected: &crate::types::FnSig,
) -> Option<Ty> {
    let mut views = classifier_callable_signatures(source, ty)
        .into_iter()
        .filter(|view| {
            matches!(
                view.kind(),
                TyKind::Fun(view)
                    if view.params.len() == expected.params.len() && view.suspend == expected.suspend
            )
        });
    match (views.next(), views.next()) {
        (view, None) => view,
        _ => None,
    }
}

/// `declared` restated as the function shape it has where `expected` is wanted: the function type
/// it is a subtype of (`KFunction1<A, B>` against `(A) -> B`), or, for a functional interface (a
/// signature-stage expectation for a SAM parameter), its single abstract method's shape, so that
/// `Comparator<T>` against `(J, J) -> Int` binds `T`.
pub(super) fn function_face(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: &crate::types::FnSig,
) -> Ty {
    classifier_callable_view(source, declared, expected).unwrap_or_else(|| {
        super::sam::semantic_sam_signature(source, declared)
            .map_or(declared, |signature| signature.function_shape())
    })
}

/// Normalize an applied Kotlin function classifier (`Function0<R>`, `Function2<A, B, R>`, …) to
/// its semantic function type. Callable nominal classifiers remain nominal even when their
/// hierarchy supplies an `invoke` signature.
pub(crate) fn declared_function_type(source: &dyn SymbolSource, ty: Ty) -> Option<Ty> {
    let internal = ty.non_null().kotlin_class_internal()?;
    source
        .classifier(internal)?
        .represents_function_type()
        .then(|| classifier_callable_signature(source, ty))
        .flatten()
        .map(|function| ty.rewrap_nullability(function))
}

impl SymbolResolver<'_> {
    /// Normalize a Kotlin function type or SAM classifier to the callable shape used to check a
    /// postponed lambda. Candidate selection still retains the nominal SAM target separately; this
    /// operation exposes only its semantic input/result contract.
    pub(crate) fn functional_expectation(&self, target: Ty) -> Option<Ty> {
        let target = target.non_null();
        if target.is_fun() {
            return Some(target);
        }
        if let Some(function) = declared_function_type(&self.src, target) {
            return Some(function);
        }
        let sam = semantic_sam_signature(&self.src, target)?;
        Some(Ty::fun_with_shape(
            sam.params,
            sam.ret,
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{Callables, LibraryType, ResolvedSymbols, TypeKind};
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, TypeNameList};

    struct Shapes {
        declarations: Vec<(TypeName, std::sync::Arc<LibraryType>)>,
    }

    impl SymbolSource for Shapes {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let identity = namespace.existing_classifier(name);
            let classifier = identity.and_then(|identity| {
                self.declarations
                    .iter()
                    .find(|(candidate, _)| *candidate == identity)
                    .map(|(_, declaration)| declaration.clone())
            });
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: crate::libraries::Callables::None,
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

    fn callable_classifier(
        direct_supertypes: impl IntoIterator<Item = TypeName>,
    ) -> std::sync::Arc<LibraryType> {
        std::sync::Arc::new(LibraryType {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            is_kotlin: true,
            is_data: false,
            is_full_value: false,
            access: crate::libraries::ClassifierAccess::Public,
            source_file: None,
            stable_declaration: None,
            is_nested: false,
            outer_instance: None,
            kind: TypeKind::Interface,
            inheritance: Default::default(),
            supertypes: direct_supertypes.into_iter().collect::<Vec<_>>().into(),
            supertype_templates: Vec::new(),
            constructors: Vec::new(),
            hidden_member_properties: Default::default(),
            hidden_constructors: Vec::new(),
            hidden_deprecated_callables: Default::default(),
            declared_callables: Default::default(),
            declared_callable_order: Vec::new(),
            members: Vec::new(),
            methods_as_declarations: false,
            companion: Vec::new(),
            constants: Default::default(),
            sam_eligible: false,
            callable_signature: Some(Ty::fun(Vec::new(), Ty::String)),
            callable_signatures: vec![Ty::fun(Vec::new(), Ty::String)],
            companion_object: None,
            qualified_name: None,
            value_underlying: None,
            value_declaration: None,
            alias_target: None,
            type_parameters: Default::default(),
            own_type_parameter_count: 0,
            sealed_subclasses: TypeNameList::new(),
            enum_entries: Vec::new(),
            enum_entries_accessor: None,
            named_parameter_lists: Vec::new(),
            annotations: Vec::new(),
            retention: None,
            annotation_targets: None,
            mapped_collection: None,
            mapped_builtin: false,
            is_external: false,
            annotation_element_defaults: Vec::new(),
            deprecation: None,
        })
    }

    #[test]
    fn only_function_classifier_representations_normalize_to_function_types() {
        let function = type_name("fixture/Function0");
        let callable_object = type_name("fixture/CallableObject");
        let source = Shapes {
            declarations: vec![
                (
                    function,
                    callable_classifier([type_name("kotlin/Function")]),
                ),
                (callable_object, callable_classifier([function])),
            ],
        };

        let expected = Ty::fun(Vec::new(), Ty::String);
        assert_eq!(
            declared_function_type(&source, Ty::obj_name(function)),
            Some(expected)
        );
        assert_eq!(
            classifier_callable_signature(&source, Ty::obj_name(callable_object)),
            Some(expected),
            "callable objects still expose invoke shape"
        );
        assert_eq!(
            declared_function_type(&source, Ty::obj_name(callable_object)),
            None,
            "callable objects must retain nominal member scope"
        );
    }

    #[test]
    fn function_classifier_normalization_keeps_the_nullability_wrapper() {
        let function = type_name("fixture/Function0");
        let callable_object = type_name("fixture/CallableObject");
        let source = Shapes {
            declarations: vec![
                (
                    function,
                    callable_classifier([type_name("kotlin/Function")]),
                ),
                (callable_object, callable_classifier([function])),
            ],
        };
        let expected = Ty::fun(Vec::new(), Ty::String);
        let plain = Ty::obj_name(function);
        assert_eq!(declared_function_type(&source, plain), Some(expected));
        assert_eq!(
            declared_function_type(&source, Ty::nullable(plain)),
            Some(Ty::nullable(expected))
        );
        assert_eq!(
            declared_function_type(&source, Ty::platform_nullable(plain)),
            Some(Ty::platform_nullable(expected))
        );
        for wrapped in [
            Ty::nullable(Ty::obj_name(callable_object)),
            Ty::platform_nullable(Ty::obj_name(callable_object)),
        ] {
            assert_eq!(
                declared_function_type(&source, wrapped),
                None,
                "a nominal callable object stays nominal under {wrapped:?}"
            );
        }
    }

    #[test]
    fn applied_callable_classifier_preserves_nullable_arguments() {
        let callable = type_name("fixture/Callable1");
        let parameter = "P".to_string();
        let mut declaration = (*callable_classifier([])).clone();
        declaration.type_parameters = crate::types::TypeParameters::new(
            vec![parameter.clone()],
            vec![vec![Ty::obj("kotlin/Any")]],
            vec![crate::types::TypeVariance::In],
        );
        declaration.callable_signature = Some(Ty::fun(
            vec![Ty::ty_param(&parameter, Ty::obj("kotlin/Any"))],
            Ty::Unit,
        ));
        declaration.callable_signatures = vec![declaration.callable_signature.unwrap()];
        let source = Shapes {
            declarations: vec![(callable, std::sync::Arc::new(declaration))],
        };
        assert_eq!(
            classifier_callable_signature(
                &source,
                Ty::obj_args_name(callable, &[Ty::nullable(Ty::String)]),
            ),
            Some(Ty::fun(vec![Ty::nullable(Ty::String)], Ty::Unit)),
        );
    }

    #[test]
    fn classifier_preserves_multiple_inherited_callable_shapes() {
        let zero = type_name("fixture/Function0");
        let one = type_name("fixture/Function1");
        let both = type_name("fixture/Both");
        let mut one_declaration = (*callable_classifier([])).clone();
        one_declaration.callable_signature = Some(Ty::fun(vec![Ty::Int], Ty::String));
        one_declaration.callable_signatures = vec![one_declaration.callable_signature.unwrap()];
        let mut both_declaration = (*callable_classifier([zero, one])).clone();
        both_declaration.callable_signature = None;
        both_declaration.callable_signatures.clear();
        let source = Shapes {
            declarations: vec![
                (zero, callable_classifier([])),
                (one, std::sync::Arc::new(one_declaration)),
                (both, std::sync::Arc::new(both_declaration)),
            ],
        };

        let signatures = classifier_callable_signatures(&source, Ty::obj_name(both));
        assert_eq!(signatures.len(), 2);
        assert!(signatures.contains(&Ty::fun(Vec::new(), Ty::String)));
        assert!(signatures.contains(&Ty::fun(vec![Ty::Int], Ty::String)));
    }

    /// A class implementing `(Int) -> String` and `(String, String) -> String` reaches a
    /// `(T, T) -> String` formal through the two-parameter view whichever supertype is listed
    /// first; the other view contributes nothing to `T`.
    #[test]
    fn a_function_formal_reads_the_nominal_view_of_its_own_arity() {
        let one = type_name("fixture/Function1");
        let two = type_name("fixture/Function2");
        let mut one_declaration = (*callable_classifier([])).clone();
        one_declaration.callable_signature = Some(Ty::fun(vec![Ty::Int], Ty::String));
        one_declaration.callable_signatures = vec![one_declaration.callable_signature.unwrap()];
        let mut two_declaration = (*callable_classifier([])).clone();
        two_declaration.callable_signature =
            Some(Ty::fun(vec![Ty::String, Ty::String], Ty::String));
        two_declaration.callable_signatures = vec![two_declaration.callable_signature.unwrap()];
        let one_first = type_name("fixture/BothOneFirst");
        let two_first = type_name("fixture/BothTwoFirst");
        let mut one_first_declaration = (*callable_classifier([one, two])).clone();
        one_first_declaration.callable_signature = None;
        one_first_declaration.callable_signatures.clear();
        let mut two_first_declaration = (*callable_classifier([two, one])).clone();
        two_first_declaration.callable_signature = None;
        two_first_declaration.callable_signatures.clear();
        let source = Shapes {
            declarations: vec![
                (one, std::sync::Arc::new(one_declaration)),
                (two, std::sync::Arc::new(two_declaration)),
                (one_first, std::sync::Arc::new(one_first_declaration)),
                (two_first, std::sync::Arc::new(two_first_declaration)),
            ],
        };
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("T", any);
        let signature = crate::symbol_resolver::GenericSig {
            formals: vec![crate::types::TyParamName::new("T")],
            formal_bounds: vec![vec![any]],
            receiver: None,
            params: vec![Ty::fun(vec![formal, formal], Ty::String), formal, formal],
            ret: Ty::String,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };
        for both in [one_first, two_first] {
            let inferred =
                crate::symbol_resolver::generic_inference::infer_generic_call_constraints_from_symbols(
                    &source,
                    &signature,
                    [
                        (0, Ty::obj_name(both), false),
                        (1, Ty::String, false),
                        (2, Ty::String, false),
                    ],
                    None,
                );
            assert_eq!(inferred.bindings.get("T"), Some(&Ty::String), "{both:?}");
            assert_eq!(
                inferred.upper_bounds.get("T"),
                Some(&vec![Ty::String]),
                "only the two-parameter view bounds T for {both:?}"
            );
        }
    }
}
