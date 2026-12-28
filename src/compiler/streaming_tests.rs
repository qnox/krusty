use super::*;
use crate::backend::{Artifact, CheckedIrFile};
use crate::compilation_target::CompilationTarget;
use crate::features::{LangFeatures, Session};
use crate::frontend::analyze_source_set_in_and_prepare;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;
use crate::types::{Ty, TyKind};

#[test]
fn local_members_share_their_published_lexical_checker_root() {
    let inputs = [SourceInput::kotlin(include_str!(
        "../../tests/fixtures/body_roots/selectedConstructorNamespaces.kt"
    ))
    .with_file_stem("CompilerBodyRoots")];
    let mut diagnostics = DiagSink::new();
    let mut analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis
        .streamed
        .take()
        .expect("finalized header inventory");
    let (index, _, _, _) = streamed.module.into_parts();
    let file = &analysis.files[0];
    let source = crate::fir::SourceFileId::from_raw(0);
    let active = crate::fir::ActiveSourceDeclarations::bind_complete_source(file, source, &index)
        .expect("same-source declaration bindings");
    let work = active
        .ordinary_body_work(file, source, &index)
        .expect("ordinary body inventory");
    let readers = work
        .iter()
        .filter(|unit| {
            active
                .function(file, unit.declaration)
                .is_some_and(|function| function.name == "read")
        })
        .map(|unit| unit.declaration)
        .collect::<Vec<_>>();
    assert_eq!(readers.len(), 2);
    let expected = active
        .stable_declarations()
        .find(|declaration| {
            active
                .function(file, *declaration)
                .is_some_and(|function| function.name == "selectedInputs")
        })
        .expect("the source function owns both local Reader declarations");
    let groups = active_body_check_groups(work, file, &active, &index);
    for reader in readers {
        let group = groups
            .iter()
            .find(|group| group.work.iter().any(|unit| unit.declaration == reader))
            .expect("every Reader method belongs to one checked group");
        assert_eq!(group.root, expected, "Reader method {reader:?}");
    }
}

struct SharedClassCaptureBackend;

struct PackageDeclarationBackend;

struct RecoveryMustNotLowerBackend;

impl Backend for RecoveryMustNotLowerBackend {
    type State = ();

    fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
        CompilationTarget::Jvm
    }

    fn lower_ir_file(
        &self,
        _file: CheckedIrFile<'_>,
        _state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        panic!("diagnostic recovery must not reach common lowering")
    }

    fn finalize(&self, _state: Self::State, _module_name: &str) -> Vec<Artifact> {
        panic!("diagnostic recovery must not finalize backend output")
    }
}

fn empty_signature_recovery_analysis() -> StreamingSourceSetAnalysis {
    let mut setup_diags = DiagSink::new();
    let symbols = crate::frontend::collect_signatures(&[], &mut setup_diags)
        .into_pass_two_symbols(CompilationTarget::Jvm);
    assert!(setup_diags.diags.is_empty());
    StreamingSourceSetAnalysis {
        target: CompilationTarget::Jvm,
        symbols,
        reparse_sources: crate::frontend::ReparseSources::new(Session::default()),
        streamed: Some(crate::frontend::StreamedPassState {
            module: crate::fir::FrontendModule::new(
                crate::fir::ResolvedModuleIndex::default(),
                crate::fir::InlineBodyStore::default(),
                crate::fir::DefaultArgumentStore::default(),
                crate::fir::SourceMap::default(),
            ),
            diagnostic_recovery: true,
        }),
    }
}

#[test]
fn unattributed_signature_failure_reports_one_deterministic_internal_error() {
    let mut diagnostics = DiagSink::new();
    diagnostics.set_file(9);

    let outputs = emit_analyzed(
        empty_signature_recovery_analysis(),
        &[],
        &RecoveryMustNotLowerBackend,
        &mut diagnostics,
    );

    assert_eq!(outputs, []);
    assert_eq!(diagnostics.diags.len(), 1);
    let diagnostic = &diagnostics.diags[0];
    assert_eq!(diagnostic.file, 0);
    assert_eq!(diagnostic.span, Span::new(0, 0));
    assert_eq!(diagnostic.editor_span, None);
    assert_eq!(diagnostic.severity, crate::diag::Severity::Error);
    assert_eq!(diagnostic.kind, crate::diag::DiagnosticKind::Compiler);
    assert_eq!(
        diagnostic.msg,
        "internal error: module signatures were not finalized and no source diagnostic explains it"
    );
    assert!(diagnostic.identity.is_none());
    assert_eq!(
        diagnostics.render_all(&[("Recovery.kt", "")], crate::diag::DiagnosticNames::Hidden),
        "Recovery.kt:1:1: error: internal error: module signatures were not finalized and no source diagnostic explains it\n"
    );
}

#[test]
fn recorded_pass_one_failure_names_its_declaration_instead_of_the_generic_error() {
    let mut diagnostics = DiagSink::new();
    diagnostics.record_unexplained_failure(
        0,
        Span::new(4, 5),
        "the signature of this function could not be determined and no finding explains it",
    );

    let outputs = emit_analyzed(
        empty_signature_recovery_analysis(),
        &[],
        &RecoveryMustNotLowerBackend,
        &mut diagnostics,
    );

    assert_eq!(outputs, []);
    assert_eq!(diagnostics.diags.len(), 1);
    assert_eq!(
        diagnostics.render_all(
            &[("Recovery.kt", "fun f() = g()\n")],
            crate::diag::DiagnosticNames::Hidden
        ),
        "Recovery.kt:1:5: error: internal error: the signature of this function could not be determined and no finding explains it\nfun f() = g()\n    ^\n"
    );
}

#[test]
fn attributed_signature_failure_is_not_duplicated_by_recovery() {
    let mut diagnostics = DiagSink::new();
    diagnostics.set_file(7);
    diagnostics.error(Span::new(1, 2), "existing signature error");

    let outputs = emit_analyzed(
        empty_signature_recovery_analysis(),
        &[],
        &RecoveryMustNotLowerBackend,
        &mut diagnostics,
    );

    assert_eq!(outputs, []);
    assert_eq!(diagnostics.diags.len(), 1);
    let diagnostic = &diagnostics.diags[0];
    assert_eq!(diagnostic.file, 7);
    assert_eq!(diagnostic.span, Span::new(1, 2));
    assert_eq!(diagnostic.editor_span, None);
    assert_eq!(diagnostic.severity, crate::diag::Severity::Error);
    assert_eq!(diagnostic.kind, crate::diag::DiagnosticKind::Compiler);
    assert_eq!(diagnostic.msg, "existing signature error");
    assert!(diagnostic.identity.is_none());
    assert_eq!(
        diagnostics.render("Existing.kt", "abc"),
        "Existing.kt:1:2: error: existing signature error\nabc\n ^\n"
    );
}

impl Backend for SharedClassCaptureBackend {
    type State = u8;

    fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
        CompilationTarget::Jvm
    }

    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        if file.ir.shared_class_capture_fields.len() != 1 {
            return Vec::new();
        }
        let (&(class, field), &element) = file
            .ir
            .shared_class_capture_fields
            .iter()
            .next()
            .expect("one shared class capture");
        let declaration = &file.ir.classes[class as usize];
        if element == Ty::String {
            *state |= 1;
        }
        if declaration.is_anonymous_object
            && field == 0
            && declaration.fields[field as usize].ty == Ty::String
            && declaration.ctor_args[field as usize].ty == Ty::String
        {
            *state |= 2;
        }
        if file.ir.exprs.iter().any(|expression| {
            matches!(
                expression,
                crate::ir::IrExpr::New {
                    internal,
                    ctor_params: Some(parameters),
                    ..
                } if *internal == declaration.fq_name_id()
                    && parameters.first() == Some(&Ty::String)
            )
        }) {
            *state |= 4;
        }
        Vec::new()
    }

    fn finalize(&self, state: Self::State, _module_name: &str) -> Vec<Artifact> {
        vec![("shared-capture.out".to_string(), vec![state])]
    }
}

impl Backend for PackageDeclarationBackend {
    type State = u8;

    fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
        CompilationTarget::Jvm
    }

    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        let [function] = file.ir.package_functions.as_slice() else {
            return Vec::new();
        };
        if function.name == "pick"
            && function.inline
            && function
                .receiver
                .is_some_and(|receiver| receiver.is_ty_param())
            && function.params == [("value".to_owned(), Ty::String)]
            && function.param_defaults == [true]
            && function.ret == Ty::String
            && function.type_params.len() == 1
            && function.type_params[0].reified
            && !function.spellings.ret.is_none()
            && !function.spellings.param(0).is_none()
        {
            *state |= 1;
        }
        let [property] = file.ir.package_properties.as_slice() else {
            return Vec::new();
        };
        if property.name == "answer"
            && property.ty == Ty::Int
            && property.is_const
            && property.has_constant
            && property.has_backing_field
        {
            *state |= 2;
        }
        let [alias] = file.ir.package_type_aliases.as_slice() else {
            return Vec::new();
        };
        if alias.name == "Label" && alias.expansion == Ty::String && alias.formals.is_empty() {
            *state |= 4;
        }
        Vec::new()
    }

    fn finalize(&self, state: Self::State, _module_name: &str) -> Vec<Artifact> {
        vec![("package-declarations.out".to_string(), vec![state])]
    }
}

#[test]
fn pass_two_publishes_backend_neutral_shared_anonymous_class_capture() {
    let inputs = [SourceInput::kotlin(
        r#"interface Setter { fun set(value: String) }
           fun box(): String {
               var result = "fail"
               val setter = object : Setter {
                   override fun set(value: String) { result = value }
               }
               setter.set("OK")
               return result
           }"#,
    )
    .with_file_stem("SharedAnonymousCapture")];
    let stems = ["SharedAnonymousCapture".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(analysis.files.is_empty());
    assert!(analysis.types.is_empty());
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    let artifacts = emit_analyzed(
        analysis,
        &stems,
        &SharedClassCaptureBackend,
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    assert_eq!(artifacts, [("shared-capture.out".to_string(), vec![7])]);
}

#[test]
fn pass_two_publishes_complete_package_declarations_into_common_ir() {
    let inputs = [SourceInput::kotlin(
        r#"typealias Label = String
           const val answer: Int = 42
           inline fun <reified T> T.pick(value: Label = "x"): Label = value"#,
    )
    .with_file_stem("PackageDeclarations")];
    let stems = ["PackageDeclarations".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(analysis.files.is_empty());
    assert!(analysis.types.is_empty());
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    let artifacts = emit_analyzed(
        analysis,
        &stems,
        &PackageDeclarationBackend,
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    assert_eq!(
        artifacts,
        [("package-declarations.out".to_string(), vec![7])]
    );
}

#[test]
fn pass_two_preserves_definitely_non_null_generic_parameter_shape() {
    let inputs =
        [
            SourceInput::kotlin("fun <T> f(x: T & Any): T & Any = x\nclass C<T>(val x: T & Any)")
                .with_file_stem("DefinitelyNonNullSignature"),
        ];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize the stable module")
        .module
        .index();
    let source = crate::fir::StreamedModuleSymbols::for_file(index, 0);
    let symbols = crate::symbol_source::SymbolSource::symbols(
        &source,
        crate::symbol_source::SymbolNamespace::Package(crate::types::TypeName::ROOT),
        "f",
    );
    let crate::libraries::Callables::Functions(functions) = &symbols.callables else {
        panic!("f must be projected as a stable function");
    };
    let [function] = functions.overloads.as_slice() else {
        panic!("expected one f overload");
    };
    let signature = function.semantic_signature();
    let [formal] = signature.formals.as_slice() else {
        panic!("f must retain one generic formal");
    };
    let [parameter] = signature.params.as_slice() else {
        panic!("f must retain one parameter");
    };
    // Written `T & Any` over a nullable-bounded `T` is the intersection around the original
    // parameter, which keeps both its identity and its nullable bound.
    let TyKind::DefinitelyNotNull(original) = parameter.kind() else {
        panic!("T & Any must stay definitely non-null: {parameter:?}");
    };
    let TyKind::TyParam(parameter_formal, bound) = original.kind() else {
        panic!("T & Any must retain its type-parameter identity: {parameter:?}");
    };
    assert_eq!(parameter_formal, formal);
    assert!(
        bound.admits_null(),
        "the intersected parameter stays nullable"
    );
    assert!(
        signature.formal_bounds[0]
            .iter()
            .all(|bound| bound.admits_null()),
        "the declaration formal itself remains nullable"
    );

    let classifier = crate::symbol_source::SymbolSource::symbols(
        &source,
        crate::symbol_source::SymbolNamespace::Package(crate::types::TypeName::ROOT),
        "C",
    )
    .classifier
    .clone()
    .expect("C must be projected as a stable classifier");
    let [constructor] = classifier.constructors.as_slice() else {
        panic!("C must retain one constructor");
    };
    let [parameter] = constructor.params.as_slice() else {
        panic!("C must retain one constructor parameter");
    };
    let TyKind::DefinitelyNotNull(original) = parameter.kind() else {
        panic!("constructor T & Any must stay definitely non-null: {parameter:?}");
    };
    assert!(
        original.is_ty_param(),
        "constructor T & Any must retain its parameter identity: {parameter:?}"
    );
}

#[test]
fn postponed_builder_receiver_is_read_through_the_anonymous_capture_identity() {
    let inputs = [SourceInput::kotlin(
        r#"fun box(): String = Klass().buildee.produce()

           class Klass {
               val buildee = build {
                   object {
                       fun bar() { consume(foo()) }
                       private fun foo() = "OK"
                   }.bar()
               }
           }

           class Buildee<T : Any> {
               private lateinit var variable: T
               fun consume(arg: T) { variable = arg }
               fun produce(): T = variable
           }

           fun <T : Any> build(instructions: Buildee<T>.() -> Unit): Buildee<T> {
               val result = Buildee<T>()
               instructions(result)
               return result
           }"#,
    )
    .with_file_stem("PostponedBuilderCapture")];
    let stems = ["PostponedBuilderCapture".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    lower_analyzed_to_common_ir(analysis, &stems, &mut diagnostics);

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn generic_context_property_header_uses_its_stable_type_parameter() {
    let source = "// LANGUAGE: +ContextParameters\n\
                  class Result<T>(val value: T)\n\
                  context(result: Result<T>)\n\
                  val <T> current: Result<T> get() = result\n\
                  fun box(): String = \"OK\"\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("GenericContextProperty")];
    let stems = ["GenericContextProperty".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(LangFeatures::from_source(source)),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    lower_analyzed_to_common_ir(analysis, &stems, &mut diagnostics);

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn typealiased_fun_interface_constructor_reference_uses_stable_expansion() {
    let source = "fun interface Factory<A, B> { fun invoke(value: A): B }\n\
                  typealias IntFactory<R> = Factory<Int, R>\n\
                  fun accept(factory: ((Int) -> String) -> IntFactory<String>) {}\n\
                  fun box(): String { accept(::IntFactory); return \"OK\" }\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("AliasedFunInterfaceReference")];
    let stems = ["AliasedFunInterfaceReference".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    lower_analyzed_to_common_ir(analysis, &stems, &mut diagnostics);

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn pass_two_publishes_deferred_generic_local_classifier_before_common_lowering() {
    let source = "// LANGUAGE: +NestedTypeAliases +LocalTypeAliases\n\
                  fun box(): String {\n\
                      class Local<T>(val value: T)\n\
                      typealias Alias<T> = Local<T>\n\
                      Alias(\"OK\")\n\
                      return \"OK\"\n\
                  }\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("LocalTypeAlias")];
    let stems = ["LocalTypeAlias".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(LangFeatures::from_source(source)),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    lower_analyzed_to_common_ir(analysis, &stems, &mut diagnostics);

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn deeply_nested_enum_entry_inner_receiver_reaches_common_lowering() {
    let source = r#"enum class A {
        X {
            val x = "OK"
            inner class Inner {
                inner class Inner2 {
                    inner class Inner3 { val y = x }
                }
            }
            val z = Inner().Inner2().Inner3()
            override val test: String get() = z.y
        };
        abstract val test: String
    }
    fun box() = A.X.test
"#;
    let inputs = [SourceInput::kotlin(source).with_file_stem("DeepEnumEntryInner")];
    let stems = ["DeepEnumEntryInner".to_string()];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);

    lower_analyzed_to_common_ir(analysis, &stems, &mut diagnostics);

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn qualified_overloaded_call_with_not_null_wrapped_call_argument_finalizes_signature() {
    let helper = SourceInput::kotlin(
        "package helper\n\
         fun pick(s: String): String = s\n\
         fun pick(n: Int): Int = n\n\
         fun nullableStr(): String? = \"ok\"\n\
         fun nullableInt(): Int? = 7\n",
    )
    .with_file_stem("Helper");
    let main_source = SourceInput::kotlin(
        "val a = helper.pick(helper.nullableStr()!!)\n\
         fun b() = helper.pick(helper.nullableInt()!!)\n",
    )
    .with_file_stem("Main");
    let inputs = [helper, main_source];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let streamed = analysis
        .streamed
        .as_ref()
        .expect("qualified overloaded calls with `!!`-wrapped call arguments must finalize");
    assert!(
        !streamed.diagnostic_recovery,
        "finalized module must not enter signature diagnostic recovery"
    );
    let census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
}

#[test]
fn qualified_unresolved_call_with_not_null_wrapped_call_argument_reports_source_diagnostic() {
    let source = "fun nullableStr(): String? = \"ok\"\n\
                  fun bad() = Missing.pick(nullableStr()!!)\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("UnresolvedQualified")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );

    let _outputs = emit_analyzed(
        analysis,
        &["UnresolvedQualified".to_string()],
        &RecoveryMustNotLowerBackend,
        &mut diagnostics,
    );

    assert_eq!(diagnostics.diags.len(), 1, "{:?}", diagnostics.diags);
    let diagnostic = &diagnostics.diags[0];
    assert_eq!(diagnostic.severity, crate::diag::Severity::Error);
    assert_eq!(diagnostic.file, 0);
    assert_eq!(
        &source[diagnostic.span.lo as usize..diagnostic.span.hi as usize],
        "Missing"
    );
    assert_eq!(diagnostic.msg, "Unresolved reference 'Missing'.");
    assert_eq!(
        diagnostics.render_all(
            &[("UnresolvedQualified.kt", source)],
            crate::diag::DiagnosticNames::Hidden,
        ),
        "UnresolvedQualified.kt:2:13: error: unresolved reference 'Missing'.\n\
         fun bad() = Missing.pick(nullableStr()!!)\n            ^^^^^^^\n"
    );
}
