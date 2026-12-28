//! Templates of the stdlib's inline functions: a body that only uses forms body lowering models is
//! lowered into the calling file with its provider record's type parameters and expansion modes,
//! and any other body leaves the file as it was.

use super::*;
use crate::libraries::ExternalCallableRealization;
use crate::types::{InlineExpansionMode, InlineParameterModifier};

/// The provider record of the one `kotlin` package function `name`.
fn kotlin_function(libraries: &KlibLibraries, name: &str) -> ExternalCallableRealization {
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), name);
    let [function] = symbols.callables.functions() else {
        panic!("expected one `kotlin.{name}`");
    };
    let target = function
        .callable
        .external_identity
        .expect("a KLIB function carries its provider identity");
    libraries
        .external_callable(target)
        .expect("the provider realizes its own identity")
}

/// Lower the template of `selected` with the provider's own identities for its calls.
fn template(
    ir: &mut IrFile,
    libraries: &KlibLibraries,
    selected: &ExternalCallableRealization,
) -> Result<KlibInlineTemplate, crate::klib_lowering::KlibBodyDecline> {
    let hierarchy = checked_template_facts(libraries, selected);
    let callees = TemplateCallees {
        declarations: libraries.declaration_bodies(),
        references: libraries.reference_bindings(),
        source: libraries,
        dependency_facts: &hierarchy,
        compiler_implemented: &|_| false,
        reified_marker: &|_| None,
    };
    lower_inline_template(ir, selected, libraries.inline_declaration_bodies(), callees)
        .expect("a KLIB function")
}

#[test]
fn iterable_star_template_preserves_the_serialized_readable_iterator_result() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/collections")),
        "filterIsInstance",
    );
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let receiver = Ty::obj_args("kotlin/collections/Iterable", &[Ty::star_projection(any)]);
    let matching = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| function.semantic_receiver() == Some(receiver))
        .collect::<Vec<_>>();
    let [selected] = matching.as_slice() else {
        panic!("one Iterable<*>.filterIsInstance declaration");
    };
    let selected = libraries
        .external_callable(
            selected
                .callable
                .external_identity
                .expect("provider identity"),
        )
        .expect("selected realization");
    assert!(selected.callable.inline.must_inline());
    let mut ir = IrFile::default();
    let lowered = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("Iterable<*>.filterIsInstance: {decline}"));
    assert_eq!(
        ir.functions[lowered.function as usize].params,
        selected.callable.params
    );
    let iterable = libraries
        .classifier(type_name("kotlin/collections/Iterable"))
        .expect("Iterable declaration");
    let [iterator] = iterable.declared_callables["iterator"].functions() else {
        panic!("one authenticated Iterable.iterator declaration");
    };
    let iterator = iterator
        .callable
        .external_identity
        .expect("iterator provider identity");
    let readable_iterator = Ty::obj_args("kotlin/collections/Iterator", &[any]);
    let iterator_results = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(index, expression)| {
            let IrExpr::Call { callee, .. } = expression else {
                return None;
            };
            let Callee::External { target, ret, .. } = callee.as_ref() else {
                return None;
            };
            (*target == iterator).then_some((*ret, ir.checked_type(index as u32)))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        iterator_results,
        [(readable_iterator, Some(readable_iterator))]
    );
    validated(&ir);
}

#[test]
fn default_null_checks_lower_branch_local_returns_in_prepared_inline_blocks() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    for name in ["requireNotNull", "checkNotNull"] {
        let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), name);
        let selected = symbols
            .callables
            .functions()
            .iter()
            .filter(|function| function.callable.params.len() == 1)
            .collect::<Vec<_>>();
        let [selected] = selected.as_slice() else {
            panic!("expected one single-argument `kotlin.{name}`");
        };
        let selected = libraries
            .external_callable(
                selected
                    .callable
                    .external_identity
                    .expect("provider identity"),
            )
            .expect("the selected declaration is realized");
        let mut ir = IrFile::default();
        let template = template(&mut ir, &libraries, &selected)
            .unwrap_or_else(|decline| panic!("{name}: {decline}"));
        assert_eq!(
            ir.functions[template.function as usize].ret,
            selected.callable.ret
        );
        validated(&ir);
    }
}

/// `require(value)` declares `returns() implies value`, which the body lowering reads as the
/// proof its condition operand gives the code after the call; `requireNotNull` declares the
/// non-null form instead.
#[test]
fn require_declares_its_condition_true_after_the_call_returns() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "require");
    let selected = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| function.callable.params.first() == Some(&Ty::Boolean))
        .map(|function| {
            let declaration = libraries
                .external_callable(
                    function
                        .callable
                        .external_identity
                        .expect("provider identity"),
                )
                .expect("the selected declaration is realized");
            let callable = declaration.klib_body_callable().expect("a KLIB body");
            (callable.params().len(), callable.true_after_return())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        selected.len(),
        2,
        "require(Boolean) and require(Boolean, ()->Any)"
    );
    for (_, positions) in selected {
        assert_eq!(positions, [0]);
    }
}

#[test]
fn selected_suspend_inline_template_keeps_its_unintercepted_suspension_block() {
    use crate::compilation_target::CompilationTarget::{WasmJs, WasmWasi};

    for target in [WasmJs, WasmWasi] {
        let Some(stdlib) = crate::toolchain::kotlin_stdlib_klib(target) else {
            assert!(
                std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
                "the exact {target:?} stdlib is required"
            );
            continue;
        };
        let libraries =
            KlibLibraries::open(&[crate::klib_libraries::KlibLibraryInput::platform_stdlib(
                stdlib,
                crate::klib_libraries::KlibStdlibSemantics::Wasm,
            )])
            .expect("open the Wasm stdlib");
        let symbols = libraries.symbols(
            SymbolNamespace::Package(type_name("kotlin/coroutines")),
            "suspendCoroutine",
        );
        let selected = symbols
            .callables
            .functions()
            .iter()
            .filter(|function| function.callable.suspend && function.callable.inline.must_inline())
            .collect::<Vec<_>>();
        let [selected] = selected.as_slice() else {
            panic!("expected one selected suspend inline `suspendCoroutine`");
        };
        let identity = selected
            .callable
            .external_identity
            .expect("a KLIB suspend function carries its provider identity");
        let selected = libraries
            .external_callable(identity)
            .expect("the provider realizes the selected identity");
        let mut ir = IrFile::default();

        let template = template(&mut ir, &libraries, &selected)
            .unwrap_or_else(|decline| panic!("suspendCoroutine: {decline}"));

        assert!(ir.inline_only_fns.contains(&template.function));
        assert_eq!(ir.intrinsic_suspension_points.len(), 1);
        let point = *ir.intrinsic_suspension_points.keys().next().unwrap();
        // The continuation can be passed directly to a lambda or read inside an already inlined
        // argument block. Both producers mark that operation as the suspension point.
        let mut operands = vec![point];
        let uses_continuation = loop {
            let Some(operand) = operands.pop() else {
                break false;
            };
            if matches!(ir.expr(operand), IrExpr::CurrentContinuation) {
                break true;
            }
            crate::ir::for_each_child(&ir.exprs, operand, &mut |child| operands.push(child));
        };
        assert!(
            uses_continuation,
            "{target:?} suspension point does not use the caller's continuation"
        );
    }
}

#[test]
fn array_sum_template_keeps_its_selected_receiver_contract() {
    extension_template(
        "kotlin/collections",
        "sumOf",
        Ty::obj("kotlin/IntArray"),
        &[Ty::fun(vec![Ty::Int], Ty::Int)],
    );
}

#[test]
fn map_keeps_the_authenticated_collection_sizing_call_and_receiver_coordinate() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let package = SymbolNamespace::Package(type_name("kotlin/collections"));
    let helper_symbols = libraries.symbols(package, "collectionSizeOrDefault");
    let [helper] = helper_symbols.callables.functions() else {
        panic!("expected one collectionSizeOrDefault declaration");
    };
    let target = helper.callable.external_identity.expect("helper identity");
    let helper = libraries
        .external_callable(target)
        .expect("helper realization");
    assert_eq!(
        helper.callable.compiler_intrinsic,
        Some(crate::libraries::CompilerIntrinsic::CollectionSizeOrDefault)
    );
    let map_symbols = libraries.symbols(package, "map");
    let selected = map_symbols
        .callables
        .functions()
        .iter()
        .filter(|function| {
            function.semantic_receiver().and_then(Ty::obj_internal)
                == Some(type_name("kotlin/collections/Iterable"))
        })
        .collect::<Vec<_>>();
    let [selected] = selected.as_slice() else {
        panic!("expected one Iterable.map");
    };
    let selected = libraries
        .external_callable(selected.callable.external_identity.expect("map identity"))
        .expect("map realization");
    let mut ir = IrFile::default();
    let lowered = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("Iterable.map: {decline}"));
    assert_eq!(
        ir.functions[lowered.function as usize].params,
        selected.callable.params
    );
    let calls = ir
        .exprs
        .iter()
        .filter_map(|expression| {
            let IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } = expression
            else {
                return None;
            };
            let Callee::External {
                target: called,
                params,
                ret,
                extension_receiver_parameter,
                substitutions,
                ..
            } = callee.as_ref()
            else {
                return None;
            };
            (*called == target).then_some((
                dispatch_receiver.is_some(),
                params.clone(),
                *ret,
                *extension_receiver_parameter,
                args.len(),
                substitutions.clone(),
            ))
        })
        .collect::<Vec<_>>();
    // The prepared stdlib body explicitly serializes TYPE_ARG Any? on this call, rather than
    // map's reconstructed declaration formal. Preserve that instantiation as well as its target.
    let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    assert_eq!(
        calls,
        vec![(
            false,
            vec![Ty::obj_args("kotlin/collections/Iterable", &[any]), Ty::Int],
            Ty::Int,
            Some(0),
            2,
            vec![crate::ir::IrCheckedSubstitution {
                parameter: crate::fir::FirTypeParameterRef::External {
                    callable: target,
                    ordinal: 0
                },
                reified: false,
                value: any,
                reified_runtime: any,
                additional_bounds: Vec::new(),
            }]
        )]
    );
    validated(&ir);
}

#[test]
fn collection_to_typed_array_uses_the_selected_array_allocation() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/collections")),
        "toTypedArray",
    );
    let selected = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| {
            function.semantic_receiver().is_some_and(|receiver| {
                receiver.obj_internal() == Some(type_name("kotlin/collections/Collection"))
            })
        })
        .collect::<Vec<_>>();
    let [selected] = selected.as_slice() else {
        panic!("expected one Collection.toTypedArray declaration");
    };
    let selected = libraries
        .external_callable(
            selected
                .callable
                .external_identity
                .expect("provider identity"),
        )
        .expect("the selected declaration is realized");
    let mut ir = IrFile::default();
    template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("Collection.toTypedArray: {decline}"));
    let array = libraries
        .classifier(crate::types::wk::array())
        .expect("Array declaration");
    let constructors = array
        .constructors
        .iter()
        .filter(|constructor| constructor.params == [Ty::Int])
        .collect::<Vec<_>>();
    let [constructor] = constructors.as_slice() else {
        panic!("expected one Array allocation constructor");
    };
    let realized = libraries
        .external_callable(constructor.external_identity.expect("constructor identity"))
        .expect("the selected constructor is realized");
    assert_eq!(
        realized.callable.semantic_role,
        Some(crate::types::SemanticCallRole::KotlinArrayAllocation)
    );
    let allocations = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::NewArray { array_type, .. } => Some(*array_type),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        allocations,
        vec![Ty::array(Ty::nullable(Ty::obj_name(
            crate::types::wk::any()
        )))]
    );
    validated(&ir);
}

#[test]
fn the_stdlib_array_initializing_constructor_is_an_array_initialization() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let array = libraries
        .classifier(crate::types::wk::array())
        .expect("Array declaration");
    let constructors = array
        .constructors
        .iter()
        .filter(|constructor| constructor.params.len() == 2 && constructor.params[0] == Ty::Int)
        .collect::<Vec<_>>();
    let [constructor] = constructors.as_slice() else {
        panic!("expected one Array initializing constructor");
    };
    let realized = libraries
        .external_callable(constructor.external_identity.expect("constructor identity"))
        .expect("the selected constructor is realized");
    let declaration = crate::klib_lowering::constructor_calls::authenticate(
        realized
            .klib_body_callable()
            .expect("constructor declaration"),
        libraries.declaration_bodies(),
    )
    .expect("the serialized constructor agrees with the selected declaration");
    assert!(declaration.array_initializer_element().is_some());
}

#[test]
fn a_primitive_array_initializing_constructor_is_authenticated_as_an_array_initializer() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let array = libraries
        .classifier(crate::types::type_name("kotlin/IntArray"))
        .expect("IntArray declaration");
    let constructors = array
        .constructors
        .iter()
        .filter(|constructor| constructor.params.len() == 2 && constructor.params[0] == Ty::Int)
        .collect::<Vec<_>>();
    let [constructor] = constructors.as_slice() else {
        panic!("expected one IntArray initializing constructor");
    };
    let realized = libraries
        .external_callable(constructor.external_identity.expect("constructor identity"))
        .expect("the selected constructor is realized");
    let declaration = crate::klib_lowering::constructor_calls::authenticate(
        realized
            .klib_body_callable()
            .expect("constructor declaration"),
        libraries.declaration_bodies(),
    )
    .expect("the serialized constructor agrees with the selected declaration");
    assert_eq!(declaration.array_initializer_element(), Some(Ty::Int));
}

#[test]
fn unsigned_array_iteration_template_keeps_its_selected_receiver_contract() {
    extension_template(
        "kotlin/collections",
        "forEach",
        Ty::obj("kotlin/UByteArray"),
        &[Ty::fun(vec![Ty::UByte], Ty::Unit)],
    );
}

#[test]
fn text_trim_template_keeps_its_selected_receiver_contract() {
    extension_template("kotlin/text", "trim", Ty::String, &[]);
}

fn extension_template(package: &str, name: &str, receiver: Ty, parameters: &[Ty]) {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name(package)), name);
    let selected = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| {
            function.semantic_receiver() == Some(receiver)
                && function.semantic_params().as_ref() == parameters
        })
        .collect::<Vec<_>>();
    let [selected] = selected.as_slice() else {
        panic!("expected one `{package}.{name}` on {receiver:?}");
    };
    let selected = libraries
        .external_callable(
            selected
                .callable
                .external_identity
                .expect("provider identity"),
        )
        .expect("the selected declaration is realized");
    let mut ir = IrFile::default();
    template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("{name} on {receiver:?}: {decline}"));
    validated(&ir);
}

#[test]
fn a_scope_function_body_is_a_generic_template_that_splices_its_lambda() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    for (name, spellings, rendered) in [
        ("let", &["T", "R"][..], "scope {scope {return@Some(0) invoke(v1!: (T) -> R, v0!: T): R: Nothing}: Nothing}"),
        ("also", &["T"][..], "scope {scope {invoke(v1!: (T) -> Unit, v0!: T): Unit; return@Some(0) v0!: T: Nothing}: Nothing}"),
        (
            "takeIf",
            &["T"][..],
            "scope {scope {return@Some(0) when[invoke(v1!: (T) -> Boolean, v0!: T): Boolean -> \
             ImplicitCoercion<T?>(v0!: T): T?, else -> Null: Null]: T?: Nothing}: Nothing}",
        ),
    ] {
        let selected = kotlin_function(&libraries, name);
        let mut ir = IrFile::default();
        let template = template(&mut ir, &libraries, &selected).unwrap_or_else(|decline| panic!("{name}: {decline}"));
        let generic = selected.callable.generic_sig.as_deref().expect("generic");
        assert_eq!(template.type_parameters, generic.formals, "{name}");
        let function = &ir.functions[template.function as usize];
        assert_eq!(function.params, selected.callable.params, "{name}");
        assert_eq!(function.ret, selected.callable.ret, "{name}");
        assert!(ir.inline_fns.contains(&template.function), "{name}");
        assert!(ir.inline_only_fns.contains(&template.function), "{name}");
        assert_eq!(
            ir.inline_expansion_modes(template.function),
            Some(&[InlineExpansionMode::Receiver, InlineExpansionMode::Splice][..]),
            "{name}"
        );
        assert_eq!(
            ir.facts(template.function).params.as_ref().unwrap().inline_modifiers,
            [InlineParameterModifier::None, InlineParameterModifier::None],
            "{name}"
        );
        let mut body = normalized_labels(&render(&ir, function.body.expect("a template has a body")));
        for (formal, spelling) in generic.formals.iter().zip(spellings) {
            body = body.replace(&format!("<{formal:?}>"), spelling);
        }
        assert_eq!(body, rendered, "{name}");
        validated(&ir);
    }
}

#[test]
fn repeat_counts_its_range_loop_instead_of_iterating() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let selected = kotlin_function(&libraries, "repeat");
    let mut ir = IrFile::default();
    // `for (index in 0 until times)` in `repeat`'s body is a counted loop, as kotlinc's
    // `ForLoopsLowering` makes it: no `IntRange` is built and no iterator is called.
    let template = template(&mut ir, &libraries, &selected).expect("the real repeat template");
    let function = &ir.functions[template.function as usize];
    assert_eq!(function.params, selected.callable.params);
    assert_eq!(function.ret, selected.callable.ret);
    assert!(ir.inline_only_fns.contains(&template.function));
    let counters: Vec<Ty> = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(operation) => match operation.as_ref() {
                crate::ir::IrCheckedOperation::RangeLoop { counter, .. } => Some(*counter),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(counters, [Ty::Int]);
    let iterates = ir.exprs.iter().any(|expression| {
        let IrExpr::Call { callee, .. } = expression else {
            return false;
        };
        let Callee::External { target, .. } = callee.as_ref() else {
            return false;
        };
        let callable = libraries
            .external_callable(*target)
            .expect("a provider identity");
        matches!(callable.declaration_signature,
            Some(KlibDeclarationSignature::Public(signature))
                if signature.matches_exact(&["kotlin", "ranges"],
                    &["IntProgression", "iterator"], 8062689420742628886, 0))
    });
    assert!(!iterates, "a counted loop calls no iterator");
    validated(&ir);
}

#[test]
fn a_full_signature_mismatch_does_not_reuse_a_same_named_template() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let mut selected = kotlin_function(&libraries, "repeat");
    let forged = super::demo_package::operator(&["kotlin"], None, "repeat", &[]).0;
    let Some(KlibDeclarationSignature::Public(original)) = &selected.declaration_signature else {
        panic!("repeat has a public identity");
    };
    assert_eq!(forged.package(), original.package());
    assert_eq!(forged.declaration(), original.declaration());
    assert_ne!(forged.member_id(), original.member_id());
    let forged = KlibDeclarationSignature::Public(forged);
    selected.declaration_signature = Some(forged.clone());
    selected.dependency_callable.as_mut().unwrap().declaration = forged;
    let mut ir = IrFile::default();
    let decline = template(&mut ir, &libraries, &selected)
        .expect_err("an equal qualified spelling cannot authorize another full identity");
    assert_eq!(decline.reason(), &KlibBodyDeclineReason::Unjoined);
    assert!(ir.exprs.is_empty());
    assert!(ir.functions.is_empty());
    assert!(ir.function_facts.is_empty());
    assert!(ir.inline_only_fns.is_empty());
}

#[test]
fn a_member_copy_of_another_class_than_its_selected_owner_declines() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let class = libraries
        .symbols(SymbolNamespace::Package(type_name("kotlin")), "UInt")
        .classifier
        .clone()
        .expect("`kotlin.UInt` is declared");
    let (functions, _) = class
        .declared_callables
        .get("toInt")
        .expect("`UInt` declares `toInt`")
        .clone()
        .into_parts();
    let [function] = functions.overloads.as_slice() else {
        panic!("expected one `kotlin.UInt.toInt`");
    };
    let target = function
        .callable
        .external_identity
        .expect("a KLIB member carries its provider identity");
    let mut selected = libraries
        .external_callable(target)
        .expect("the provider realizes its own identity");
    assert_eq!(
        selected.kind,
        crate::libraries::ExternalCallableKind::Member
    );
    assert_eq!(
        selected.declaration_owner,
        Some(crate::types::SemanticCallableOwner::Classifier(type_name(
            "kotlin/UInt"
        )))
    );
    selected.declaration_owner = Some(crate::types::SemanticCallableOwner::Classifier(type_name(
        "kotlin/Int",
    )));
    let mut ir = IrFile::default();
    let decline = template(&mut ir, &libraries, &selected)
        .expect_err("the serialized copy is a member of another class");
    assert_eq!(
        decline.reason(),
        &KlibBodyDeclineReason::SignatureMismatch(format!(
            "a prepared inline copy is a member of {:?}, selected as one of {:?}",
            type_name("kotlin/UInt"),
            Some(crate::types::SemanticCallableOwner::Classifier(type_name(
                "kotlin/Int"
            )))
        ))
    );
    assert!(ir.functions.is_empty());
}

#[test]
fn a_context_function_value_is_invoked_with_its_context_arguments() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("kotlin")), "context");
    assert!(!symbols.callables.functions().is_empty());
    for function in symbols.callables.functions() {
        let target = function
            .callable
            .external_identity
            .expect("a KLIB function carries its provider identity");
        let selected = libraries
            .external_callable(target)
            .expect("the provider realizes its own identity");
        let mut ir = IrFile::default();
        let template = template(&mut ir, &libraries, &selected).unwrap_or_else(|decline| {
            panic!("`context`/{}: {decline}", selected.callable.params.len())
        });
        let body = ir.functions[template.function as usize]
            .body
            .expect("a template has a body");
        let invocations = ir
            .exprs
            .iter()
            .filter(|expression| matches!(expression, IrExpr::InvokeFunction { .. }))
            .count();
        assert_eq!(invocations, 1, "{}", render(&ir, body));
    }
}

#[test]
fn a_dependency_constructor_call_constructs_by_the_provider_identity() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let selected = kotlin_function(&libraries, "error");
    let mut ir = IrFile::default();
    let template = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`error`: {decline}"));
    let function = &ir.functions[template.function as usize];
    let construction = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            IrExpr::New {
                internal,
                args,
                ctor_params,
                external_target: Some(target),
                defaults,
                ..
            } => Some((
                *internal,
                args.len(),
                ctor_params.clone(),
                *target,
                defaults.clone(),
            )),
            _ => None,
        })
        .expect("`error` constructs its exception");
    let (internal, supplied, params, target, defaults) = construction;
    assert_eq!(internal, type_name("kotlin/IllegalStateException"));
    assert_eq!(supplied, 1);
    assert_eq!(params, Some(vec![Ty::nullable(Ty::String)]));
    assert!(defaults.is_empty());
    let constructor = libraries
        .external_callable(target)
        .expect("the provider realizes the constructor identity");
    assert_eq!(
        constructor.kind,
        crate::libraries::ExternalCallableKind::Constructor
    );
    assert_eq!(
        constructor.declaration_owner,
        Some(crate::types::SemanticCallableOwner::Classifier(type_name(
            "kotlin/IllegalStateException"
        )))
    );
    assert!(function.body.is_some());
    validated(&ir);
}

#[test]
fn a_dependency_property_read_reads_the_provider_property() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/text")),
        "isNotEmpty",
    );
    let char_sequence = Ty::obj("kotlin/CharSequence");
    let [function] = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| function.receiver.map(Ty::non_null) == Some(char_sequence))
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected one `kotlin.text.isNotEmpty` of a `CharSequence`");
    };
    let selected = libraries
        .external_callable(
            function
                .callable
                .external_identity
                .expect("a KLIB identity"),
        )
        .expect("the provider realizes its own identity");
    let mut ir = IrFile::default();
    let template = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`isNotEmpty`: {decline}"));
    let reads = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Checked(operation) => match operation.as_ref() {
                crate::ir::IrCheckedOperation::ExternalPropertyRead {
                    target,
                    dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(_),
                    arguments,
                    parameters,
                    result,
                    substitutions: _,
                    source_receiver,
                } => Some((
                    *target,
                    arguments.len(),
                    parameters.clone(),
                    *result,
                    *source_receiver,
                )),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(target, arguments, parameters, result, source_receiver)] = &reads[..] else {
        panic!("`isNotEmpty` reads one property, read {reads:?}");
    };
    assert_eq!(
        (*arguments, parameters.as_slice(), *result),
        (0, &[][..], Ty::Int)
    );
    assert_eq!(*source_receiver, Some(char_sequence));
    let property = crate::symbol_source::SymbolSource::external_property(&libraries, *target)
        .expect("the provider realizes the property identity");
    assert_eq!(property.name, "length");
    assert!(property.setter.is_none());
    assert!(ir.functions[template.function as usize].body.is_some());
    validated(&ir);
}

#[test]
fn a_member_of_a_generic_class_is_called_at_its_receiver_type_arguments() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("kotlin/collections")),
        "isNotEmpty",
    );
    let collection = type_name("kotlin/collections/Collection");
    let [function] = symbols
        .callables
        .functions()
        .iter()
        .filter(|function| {
            function
                .receiver
                .and_then(|receiver| receiver.non_null().kotlin_class_internal())
                == Some(collection)
        })
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected one `kotlin.collections.isNotEmpty` of a `Collection`");
    };
    let selected = libraries
        .external_callable(
            function
                .callable
                .external_identity
                .expect("a KLIB identity"),
        )
        .expect("the provider realizes its own identity");
    let mut ir = IrFile::default();
    let template = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`isNotEmpty`: {decline}"));
    assert_eq!(template.type_parameters.len(), 1);
    let calls = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(_),
                args,
            } => match callee.as_ref() {
                Callee::External {
                    target,
                    params,
                    ret,
                    ..
                } => Some((*target, params.clone(), *ret, args.len())),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(target, params, ret, arguments)] = &calls[..] else {
        panic!("`isNotEmpty` calls one member, called {calls:?}");
    };
    assert_eq!(
        (params.as_slice(), *ret, *arguments),
        (&[][..], Ty::Boolean, 0)
    );
    let member = libraries
        .external_callable(*target)
        .expect("the provider realizes the member identity");
    assert_eq!(member.callable.name, "isEmpty");
    assert_eq!(
        member.declaration_owner,
        Some(crate::types::SemanticCallableOwner::Classifier(collection))
    );
    validated(&ir);
}

#[test]
fn a_member_of_a_generic_class_is_a_template_over_its_class_type_parameters() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let class = libraries
        .symbols(SymbolNamespace::Package(type_name("kotlin")), "Result")
        .classifier
        .clone()
        .expect("`kotlin.Result` is declared");
    let (functions, _) = class
        .declared_callables
        .get("getOrNull")
        .expect("`Result` declares `getOrNull`")
        .clone()
        .into_parts();
    let [function] = functions.overloads.as_slice() else {
        panic!("expected one `kotlin.Result.getOrNull`");
    };
    let selected = libraries
        .external_callable(
            function
                .callable
                .external_identity
                .expect("a KLIB member carries its provider identity"),
        )
        .expect("the provider realizes its own identity");
    let [formal] = selected
        .klib_body_callable()
        .and_then(|callable| callable.class_contract())
        .expect("a member has its class contract")
        .parameters
        .formals[..]
    else {
        panic!("`Result` declares one type parameter");
    };
    let TyKind::TyParam(identity, _) = formal.kind() else {
        panic!("a class formal is a type parameter");
    };
    let mut ir = IrFile::default();
    let template = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`getOrNull`: {decline}"));
    // The copy reads the class's parameter at its erasure; a call binds it by this identity.
    assert!(template.type_parameters.is_empty());
    assert_eq!(
        template.class_type_parameters,
        vec![identity.as_str().to_owned()]
    );
    let function = &ir.functions[template.function as usize];
    assert_eq!(function.dispatch_receiver, Some(type_name("kotlin/Result")));
    assert_eq!(function.ret, Ty::nullable(formal));
    assert!(function.body.is_some());
    validated(&ir);
}

#[test]
fn generic_member_calls_in_inline_templates_preserve_member_substitutions() {
    let source = r#"
package fixture

class Holder {
    fun <R> apply(value: Int, block: (Int) -> R): R = block(value)
}

inline fun <reified T> forward(holder: Holder, crossinline block: (Int) -> T): T =
    holder.apply(4) { block(it) }
"#;
    let Some((work, libraries)) =
        super::sam_conversions::wasm_library(source, "generic_member_template")
    else {
        return;
    };
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "forward");
    let [forward] = symbols.callables.functions() else {
        panic!("expected one `fixture.forward`");
    };
    let selected = libraries
        .external_callable(
            forward
                .callable
                .external_identity
                .expect("provider identity"),
        )
        .expect("the selected declaration is realized");
    let apply_id = libraries
        .classifier(type_name("fixture/Holder"))
        .expect("Holder declaration")
        .declared_callables["apply"]
        .functions()[0]
        .callable
        .external_identity
        .expect("Holder.apply identity");

    let mut ir = IrFile::default();
    let lowered = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`forward`: {decline}"));
    let [forward_formal] = lowered.type_parameters.as_slice() else {
        panic!("expected one type parameter on `forward`");
    };
    let forward_ty = ir.functions[lowered.function as usize].ret;
    assert_eq!(
        forward_ty,
        Ty::ty_param(forward_formal, Ty::nullable(Ty::obj("kotlin/Any")))
    );
    let member_calls = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(_),
                ..
            } => match callee.as_ref() {
                Callee::External {
                    target,
                    params,
                    ret,
                    substitutions,
                    ..
                } if *target == apply_id => Some((params.clone(), *ret, substitutions.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(params, ret, substitutions)] = &member_calls[..] else {
        panic!("expected one call to `Holder.apply`, got {member_calls:?}");
    };
    assert_eq!(
        params.as_slice(),
        &[Ty::Int, Ty::fun(vec![Ty::Int], forward_ty)]
    );
    assert_eq!(*ret, forward_ty);
    assert_eq!(substitutions.len(), 1);
    assert_eq!(
        substitutions[0].parameter,
        crate::fir::FirTypeParameterRef::External {
            callable: apply_id,
            ordinal: 0,
        }
    );
    assert_eq!(substitutions[0].value, forward_ty);
    validated(&ir);
    std::fs::remove_dir_all(work).unwrap();
}

/// kotlinx.serialization's `Json.encodeToString(value)` is an inline member that forwards to the
/// generic member `encodeToString(serializer, value)` of its own class: the template calls a
/// member that declares a type parameter of its own, which each call binds from its arguments.
#[test]
fn an_inline_member_calls_a_generic_member_of_its_own_class() {
    let Some(root) = distribution_root() else {
        return;
    };
    let json = match crate::toolchain::klib_libraries_for(
        "// WITH_SERIALIZATION",
        crate::compilation_target::CompilationTarget::Native,
    ) {
        Ok(libraries) if !libraries.is_empty() => libraries,
        Ok(_) => panic!("the serialization directive selects its runtime KLIBs"),
        Err(reason) => {
            if std::env::var_os("KRUSTY_REQUIRE_KLIB").is_some() {
                panic!("{reason}");
            }
            return;
        }
    };
    let mut inputs = vec![crate::klib_libraries::KlibLibraryInput::platform_stdlib(
        root.join("klib/common/stdlib"),
        crate::klib_libraries::KlibStdlibSemantics::Native,
    )];
    inputs.extend(
        json.into_iter()
            .map(crate::klib_libraries::KlibLibraryInput::dependency),
    );
    let libraries = KlibLibraries::open(&inputs).unwrap_or_else(|error| panic!("{error}"));
    let class = libraries
        .symbols(
            SymbolNamespace::Package(type_name("kotlinx/serialization/json")),
            "Json",
        )
        .classifier
        .clone()
        .expect("`kotlinx.serialization.json.Json` is declared");
    let (functions, _) = class
        .declared_callables
        .get("encodeToString")
        .expect("`Json` declares `encodeToString`")
        .clone()
        .into_parts();
    let [function] = functions
        .overloads
        .iter()
        .filter(|function| function.callable.params.len() == 1)
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected one `Json.encodeToString(value)`");
    };
    let selected = libraries
        .external_callable(
            function
                .callable
                .external_identity
                .expect("a KLIB member carries its provider identity"),
        )
        .expect("the provider realizes its own identity");
    let mut ir = IrFile::default();
    let template = template(&mut ir, &libraries, &selected)
        .unwrap_or_else(|decline| panic!("`Json.encodeToString`: {decline}"));
    assert_eq!(template.type_parameters.len(), 1);
    let calls = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(_),
                ..
            } => match callee.as_ref() {
                Callee::External { target, params, .. } => Some((*target, params.len())),
                _ => None,
            },
            _ => None,
        })
        .filter(|(_, arity)| *arity == 2)
        .collect::<Vec<_>>();
    let [(target, _)] = &calls[..] else {
        panic!("the template calls one two-parameter member, called {calls:?}");
    };
    let member = libraries
        .external_callable(*target)
        .expect("the provider realizes the member identity");
    assert_eq!(member.callable.name, "encodeToString");
    assert_eq!(
        member
            .callable
            .generic_sig
            .as_ref()
            .map(|signature| signature.formals.len()),
        Some(1)
    );
    validated(&ir);
}
