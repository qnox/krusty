use super::*;

use crate::diag::DiagSink;
use crate::source::SourceInput;

#[test]
fn compact_calls_preserve_mapping_spread_trailing_lambda_and_type_arguments() {
    let text = r#"
fun inferred() = transform<String>(
    value = "first",
    values = *arrayOf("second"),
) { input: String -> input }
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("CallShape")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraint = graph.constraints()[0];
    let SigExpr::Call {
        target,
        arguments,
        qualified,
    } = graph.expr(constraint.result).unwrap()
    else {
        panic!("inferred signature root must remain a deferred call")
    };
    assert_eq!(qualified, None);
    let selection = graph.callable_selection(target).unwrap();
    assert!(selection.trailing_lambda);
    assert_eq!(graph.operands(selection.type_arguments).len(), 1);
    let arguments = graph.call_arguments(arguments);
    assert_eq!(arguments.len(), 3);
    assert_eq!(
        arguments[0].name.and_then(|name| graph.name(name)),
        Some("value")
    );
    assert_eq!(
        arguments[1].name.and_then(|name| graph.name(name)),
        Some("values")
    );
    assert!(arguments[1].spread);
    assert_eq!(arguments[2].name, None);
    assert!(!arguments[2].spread);
    drop(file);
    assert_eq!(graph.constraints()[0], constraint);
}

#[test]
fn compact_binary_arguments_retain_integer_literal_leaves_until_semantic_evaluation() {
    let text = "fun inferred() = consume(1_700_000_000 + 1)\n";
    let sources = [SourceInput::kotlin(text).with_file_stem("IntegerConstant")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let SigExpr::Call { arguments, .. } = graph.expr(graph.constraints()[0].result).unwrap() else {
        panic!("inferred signature root must remain a deferred call")
    };
    let [argument] = graph.call_arguments(arguments) else {
        panic!("call must retain its single compact argument")
    };
    let SigExpr::Binary {
        operator: SigBinaryOperator::Add,
        lhs,
        rhs,
        ..
    } = graph.expr(argument.value).unwrap()
    else {
        panic!("constant expression must retain its binary semantic selection")
    };
    assert_eq!(
        graph.expr(lhs),
        Some(SigExpr::IntegerLiteral(1_700_000_000))
    );
    assert_eq!(graph.expr(rhs), Some(SigExpr::IntegerLiteral(1)));
}

#[test]
fn compact_call_chain_keeps_classifier_qualified_base_call() {
    let text = r#"
fun cmp(d: JDerived) =
    Comparator.comparing(d::is1).thenComparing(d::is2)
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("QualifiedCallChain")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraint = graph.constraints()[0];
    let SigExpr::MemberCall { receiver, .. } = graph.expr(constraint.result).unwrap() else {
        panic!("outer call must remain a member call")
    };
    let SigExpr::Call {
        target,
        qualified: Some(qualified),
        ..
    } = graph.expr(receiver).unwrap()
    else {
        panic!("classifier-qualified base must remain a deferred call")
    };
    let qualified = graph.qualified_call_coordinate(qualified).unwrap();
    let selection = graph.callable_selection(target).unwrap();
    assert_eq!(graph.name(selection.spelling), Some("Comparator.comparing"));
    assert_eq!(graph.name(qualified.root), Some("Comparator"));
    assert_eq!(graph.name(qualified.first_selector), Some("comparing"));
    assert_eq!(
        graph
            .member_selection(qualified.member)
            .and_then(|member| graph.name(member.spelling)),
        Some("comparing")
    );
}

#[test]
fn compact_applied_fun_interface_member_calls_remain_constraints() {
    let text = r#"
fun interface IFoo<T> { fun foo(x: T): T }
fun interface IBar<T : Any> { fun bar(x: T): T }
fun foo1(foo: IFoo<Int>) = foo.foo(1)
fun bar1(bar: IBar<Int>) = bar.bar(1)
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("GenericFunInterfaces")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    assert_eq!(graph.constraints().len(), 2);
    assert!(graph.constraints().iter().all(|constraint| matches!(
        graph.expr(constraint.result),
        Some(SigExpr::MemberCall { .. })
    )));
}

#[test]
fn contextual_lambda_does_not_force_an_unused_receiver_into_local_member_signature() {
    let text = r#"
interface I { fun result(): String }
inline fun <T> run(block: () -> T): T = block()
inline fun inferred() = run {
    object : I {
        override fun result() = "OK"
    }
}
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("AnonymousInLambda")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let anonymous = file
        .anonymous_object_classes
        .values()
        .copied()
        .next()
        .expect("anonymous classifier");
    let crate::ast::Decl::Class(anonymous) = file.decl(anonymous) else {
        panic!("anonymous declaration must be a classifier")
    };
    let method = anonymous.methods.first().expect("anonymous member");
    let declaration = headers
        .stubs
        .iter()
        .find(|stub| stub.kind == DeclarationKind::Function && stub.range == method.span)
        .expect("anonymous member stub")
        .id;
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraint = graph
        .constraint(declaration)
        .expect("inferred member constraint");
    let SigExpr::ScopedReceiver { receiver, .. } = graph.expr(constraint.result).unwrap() else {
        panic!("local member result must retain its dispatch receiver")
    };
    assert!(matches!(
        graph.expr(receiver),
        Some(SigExpr::ClassifierType { declaration: owner, .. }) if owner != declaration
    ));
}

#[test]
fn compact_class_literals_are_not_callable_reference_lookups() {
    let text = r#"
fun unbound() = String::class
fun bound(value: String) = value::class
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("ClassLiteralSignatures")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraints = graph.constraints();
    assert_eq!(constraints.len(), 2);
    assert!(matches!(
        graph.expr(constraints[0].result),
        Some(SigExpr::ClassLiteral {
            classifier: Some(_),
            ..
        })
    ));
    assert!(matches!(
        graph.expr(constraints[1].result),
        Some(SigExpr::ClassLiteral {
            classifier: None,
            ..
        })
    ));
}

#[test]
fn compact_smartcast_of_this_scopes_the_refined_implicit_receiver() {
    let text = r#"
fun Any.lengthOrMinusOne() = if (this is Array<*>) size else -1
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("ThisSmartcastSignature")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraint = graph.constraints()[0];
    let SigExpr::Join { operands, .. } = graph.expr(constraint.result).unwrap() else {
        panic!("if-expression signature must retain its branch join")
    };
    let [then_branch, _] = graph.operands(operands) else {
        panic!("if-expression signature must retain both branches")
    };
    assert!(matches!(
        graph.expr(*then_branch),
        Some(SigExpr::ScopedReceiver { .. })
    ));
}

#[test]
fn compact_smartcast_retains_expected_type_classifier_selection() {
    let text = r#"
// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType
sealed interface Either<out E, out A> {
    data class Left<out E>(val error: E) : Either<E, Nothing>
    data class Right<out A>(val value: A) : Either<Nothing, A>
}
fun <E, A> Either<E, A>.getOrElse(default: A) = when (this) {
    is Left -> default
    is Right -> value
}
"#;
    let sources = [SourceInput::kotlin(text).with_file_stem("ContextualTypeSignature")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let constraint = graph.constraints()[0];
    let SigExpr::Join { operands, .. } = graph.expr(constraint.result).unwrap() else {
        panic!("when-expression signature must retain its branch join")
    };
    assert!(graph.operands(operands).iter().any(|branch| {
        let Some(SigExpr::ScopedReceiver { receiver, .. }) = graph.expr(*branch) else {
            return false;
        };
        matches!(graph.expr(receiver), Some(SigExpr::ContextualType { .. }))
    }));
}

#[test]
fn compact_mutable_local_keeps_its_declared_value_beside_assignment_flow() {
    let text = "fun inferred(flag: Boolean, x: String) = if (flag) {\n\
                \x20   var value = java.util.Collections.singletonList(x)\n\
                \x20   value = listOf(x)\n\
                \x20   value\n\
                } else java.util.Collections.singletonList(x)\n";
    let sources = [SourceInput::kotlin(text).with_file_stem("MutablePublication")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let SigExpr::Join { operands, .. } = graph.expr(graph.constraints()[0].result).unwrap() else {
        panic!("the inferred function must retain its branch join")
    };
    let [then_branch, _] = graph.operands(operands) else {
        panic!("the if expression must retain both branches")
    };
    let SigExpr::Sequence { result, .. } = graph.expr(*then_branch).unwrap() else {
        panic!("the then block must retain its source-ordered effects")
    };
    let SigExpr::MutableLocalFlow { current, declared } = graph.expr(result).unwrap() else {
        panic!("the final local read must retain current and declaration identities")
    };
    assert_ne!(current, declared);
}

#[test]
fn valueless_labelled_return_distinguishes_object_name_from_binding_read() {
    let text = "object Token\n\
                fun <T> id(t: T): T = t\n\
                fun objectName(b: Boolean) = run { if (b) return@run; Token }\n\
                fun parameterName(b: Boolean, x: Int) = run { if (b) return@run; x }\n\
                fun localBindingName(b: Boolean) = run { val r = id(1); if (b) return@run; r }\n";
    let sources = [SourceInput::kotlin(text).with_file_stem("ValuelessLabelledReturnBindings")];
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(text, &mut diagnostics);
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let mut origins = OriginStore::default();
    let mut extractor = SignatureConstraintExtractor::default();
    extractor.extract_file(&file, SourceFileId::from_raw(0), &headers.stubs, |span| {
        origins.source(SourceFileId::from_raw(0), span)
    });

    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    assert_eq!(extractor.failures(), []);
    let graph = extractor.finish().unwrap();
    let lambda_exit_tail = |constraint_index: usize| {
        let SigExpr::Call { arguments, .. } =
            graph.expr(graph.constraints()[constraint_index].result)?
        else {
            panic!("inferred function must call run")
        };
        let [argument] = graph.call_arguments(arguments) else {
            panic!("run takes one trailing lambda argument")
        };
        let lambda_result = match graph.expr(argument.value)? {
            SigExpr::ContextualFunction { result, .. } | SigExpr::Function { result, .. } => result,
            other => panic!("expected compact lambda, got {other:?}"),
        };
        let SigExpr::Sequence {
            result: exit_unit, ..
        } = graph.expr(lambda_result)?
        else {
            panic!("valueless exit must wrap result in a sequence")
        };
        let SigExpr::ExitUnit(body) = graph.expr(exit_unit)? else {
            panic!("valueless exit must keep ExitUnit node")
        };
        let SigExpr::Sequence { result: tail, .. } = graph.expr(body)? else {
            panic!("lambda body must remain a sequence")
        };
        graph.expr(tail)
    };
    assert!(matches!(lambda_exit_tail(0), Some(SigExpr::Value(_))));
    assert!(matches!(
        lambda_exit_tail(1),
        Some(SigExpr::Parameter { .. })
    ));
    assert!(matches!(lambda_exit_tail(2), Some(SigExpr::BindingRead(_))));
}

#[test]
fn receiver_and_top_level_overloads_match_lambda_literal_value_arity() {
    let text = "class Ctx(val tag: String)\n\
        class Call(val path: String)\n\
        class Builder {\n\
            fun onCallRespond(block: suspend Ctx.(Call) -> Unit) {}\n\
            fun onCallRespond(block: suspend Ctx.(Call, Any) -> Unit) {}\n\
        }\n\
        fun Builder.oneArg() = onCallRespond { call -> call.path }\n\
        fun Builder.twoArgs() = onCallRespond { call, subject -> subject.toString() }\n\
        fun topRun(block: Ctx.() -> Int): Int = block(Ctx(\"0\"))\n\
        fun topRun(block: Ctx.(Int) -> Int): Int = block(Ctx(\"1\"), 1)\n\
        fun topRun(block: Ctx.(Int, String) -> Int): Int = block(Ctx(\"2\"), 2, \"x\")\n\
        val v0 = topRun { -> tag.length }\n\
        val v1 = topRun { a -> a + tag.length }\n\
        val v2 = topRun { a, b -> a + b.length + tag.length }\n\
        val fnVal: (Ctx, Int) -> Int = { c, a -> a + c.tag.length }\n\
        val vFn = topRun(fnVal)\n\
        fun takeFn(f: (Ctx) -> Int): Int = f(Ctx(\"ok\"))\n\
        val anonRecv = takeFn(fun Ctx.(): Int = tag.length)\n\
        open class BaseNum(val n: Int)\n\
        class SubNum(n: Int) : BaseNum(n)\n\
        fun takeNum(f: () -> BaseNum): BaseNum = f()\n\
        val anonCov = takeNum(fun(): SubNum = SubNum(1))\n\
        val lambdaCov = takeNum { SubNum(2) }\n\
        fun takeNested(f: () -> (() -> BaseNum)): BaseNum = f()()\n\
        val lambdaNested = takeNested { { SubNum(3) } }\n";
    let inputs = [SourceInput::kotlin(text).with_file_stem("LambdaReceiverArity")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.as_ref().expect("Pass 1 state");
    assert!(
        !streamed.diagnostic_recovery,
        "lambda literal value-parameter arity overloads must finalize without recovery"
    );
    for (name, expected) in [
        ("oneArg", crate::types::Ty::Unit),
        ("twoArgs", crate::types::Ty::Unit),
        ("v0", crate::types::Ty::Int),
        ("v1", crate::types::Ty::Int),
        ("v2", crate::types::Ty::Int),
        ("vFn", crate::types::Ty::Int),
        ("anonRecv", crate::types::Ty::Int),
        ("anonCov", crate::types::Ty::obj("BaseNum")),
        ("lambdaCov", crate::types::Ty::obj("BaseNum")),
        ("lambdaNested", crate::types::Ty::obj("BaseNum")),
    ] {
        let ret = analysis
            .finalized_signature(name)
            .map(|sig| sig.result.get())
            .unwrap_or_else(|| panic!("finalized signature for {name}"));
        assert_eq!(ret, expected, "{name}");
    }
    let census = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn multi_family_top_level_call_skips_inapplicable_mappings_in_signature_pass() {
    let text = "interface Factory<C>\n\
        class Cfg\n\
        class App(var name: String = \"\")\n\
        class Env\n\
        class RootCfg\n\
        object CIO : Factory<Cfg>\n\
        class EngineBuilder<T>\n\
        interface ClientEngine\n\
        interface ClientFactory<T>\n\
        object OkHttp : ClientFactory<Cfg>\n\
        fun <C> launch(f: Factory<C>, port: Int = 80, host: String = \"localhost\", block: App.() -> Unit): String { val a = App(); a.block(); return \"${port}:${a.name}\" }\n\
        fun <C> launch(f: Factory<C>, env: Env, configure: C.() -> Unit = {}, block: App.() -> Unit): Int = 1\n\
        fun <C> launch(f: Factory<C>, root: RootCfg, configure: C.() -> Unit = {}): Boolean = false\n\
        fun withEngine(engine: ClientEngine, timeout: Int = 1, retries: Int = 1, block: EngineBuilder<Any?>.() -> Unit): Int = 1\n\
        fun <T> withEngine(factory: ClientFactory<T>, loader: String? = null, timeout: Int = 1, retries: Int = 1, block: EngineBuilder<T>.() -> Unit): String = \"ok\"\n\
        fun portInferred() = launch(CIO, 8080) { name = \"cio\" }\n\
        fun engineInferred() = withEngine(OkHttp) { }\n";
    let inputs = [SourceInput::kotlin(text).with_file_stem("MultiFamilyTrailingLambda")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.as_ref().expect("Pass 1 state");
    assert!(
        !streamed.diagnostic_recovery,
        "multi-family trailing-lambda calls must finalize without recovery"
    );
    for fn_name in ["portInferred", "engineInferred"] {
        let ret = analysis
            .finalized_signature(fn_name)
            .map(|sig| sig.result.get())
            .unwrap_or_else(|| panic!("finalized signature for {fn_name}"));
        assert_eq!(ret, crate::types::Ty::String, "{fn_name}");
    }
    let census = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn constructor_call_with_open_nested_generic_argument_finalizes_signature() {
    let inputs = [SourceInput::kotlin(
        "class Box(val x: String)\n\
         class PairBox<T>(val first: T, val second: T)\n\
         fun <T : Any> mk(): T = null!!\n\
         val b = Box(x = mk())\n\
         val p = PairBox(\"hi\", mk())\n\
         class Holder {\n\
             private val priv = Box(x = mk())\n\
             fun read(): String = priv.x\n\
         }\n",
    )
    .with_file_stem("CtorNestedGeneric")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.as_ref().expect("Pass 1 state");
    assert!(
        !streamed.diagnostic_recovery,
        "signatures must finalize without recovery"
    );
    let index = streamed.module.index();
    let p_prop = index
        .property_headers()
        .find(|header| index.declaration_name(header.declaration) == Some("p"))
        .and_then(|header| index.signature(header.declaration))
        .map(|signature| signature.result.get())
        .expect("finalized property p");
    assert_eq!(
        p_prop,
        crate::types::Ty::obj_args_name(
            crate::types::type_name("PairBox"),
            &[crate::types::Ty::String],
        )
    );
    let b_prop = index
        .property_headers()
        .find(|header| index.declaration_name(header.declaration) == Some("b"))
        .and_then(|header| index.signature(header.declaration))
        .map(|signature| signature.result.get())
        .expect("finalized property b");
    assert_eq!(b_prop, crate::types::Ty::obj("Box"));

    let census = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}

#[test]
fn constructor_call_with_star_projected_lambda_result_finalizes_signature() {
    let inputs = [SourceInput::kotlin(
        "interface Output<T>\n\
         class Call<T : Output<*>>(val value: T)\n\
         class Unchecked<T : Output<*>>(val name: String, val resolve: () -> Call<T>?)\n\
         private fun resolveStored(): Call<*>? = null\n\
         class Impl {\n\
             fun inferred() = Unchecked(\"inferred\") { resolveStored() }\n\
         }\n",
    )
    .with_file_stem("CtorStarProjectedLambda")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis.streamed.as_ref().expect("Pass 1 state");
    assert!(
        !streamed.diagnostic_recovery,
        "signatures must finalize without recovery"
    );
    let index = streamed.module.index();
    let inferred_ty = index
        .callable_headers()
        .find(|header| index.declaration_name(header.declaration) == Some("inferred"))
        .and_then(|header| index.signature(header.declaration))
        .map(|signature| signature.result.get())
        .expect("finalized inferred()");
    assert_eq!(
        inferred_ty,
        crate::types::Ty::obj_args_name(
            crate::types::type_name("Unchecked"),
            &[crate::types::Ty::out_projection(
                crate::types::Ty::obj_args_name(
                    crate::types::type_name("Output"),
                    &[crate::types::Ty::star_projection(
                        crate::types::Ty::nullable(crate::types::Ty::obj("kotlin/Any")),
                    )],
                )
            )],
        )
    );

    let census = crate::frontend::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}
