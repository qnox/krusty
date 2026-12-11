//! PLATFORM: serialized KLIB closure frames, prepared-inline copies and the Native closure ABI.

use crate::common;
use krusty::backend::{Artifact, Backend, CheckedIrFile, CheckedIrUnitKind};
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

#[path = "klib_closure_frames_e2e/companion_private_members.rs"]
mod companion_private_members;

#[path = "klib_closure_frames_e2e/constructor_defaults.rs"]
mod constructor_defaults;

#[path = "klib_closure_frames_e2e/dispatched_member_defaults.rs"]
mod dispatched_member_defaults;

#[path = "klib_closure_frames_e2e/elvis_blocks.rs"]
mod elvis_blocks;

#[path = "klib_closure_frames_e2e/private_member_signatures.rs"]
mod private_member_signatures;

#[path = "klib_closure_frames_e2e/inner_classes.rs"]
mod inner_classes;

#[path = "klib_closure_frames_e2e/inline_accessor_calls.rs"]
mod inline_accessor_calls;

#[path = "klib_closure_frames_e2e/library_enums.rs"]
mod library_enums;

#[path = "klib_closure_frames_e2e/member_function_references.rs"]
mod member_function_references;

#[path = "klib_closure_frames_e2e/private_function_references.rs"]
mod private_function_references;

#[path = "klib_closure_frames_e2e/private_member_function_references.rs"]
mod private_member_function_references;

#[path = "klib_closure_frames_e2e/file_private_function_receivers.rs"]
mod file_private_function_receivers;

#[path = "klib_closure_frames_e2e/non_local_returns.rs"]
mod non_local_returns;

#[path = "klib_closure_frames_e2e/captured_vars.rs"]
mod captured_vars;

#[path = "klib_closure_frames_e2e/reified_inline_calls.rs"]
mod reified_inline_calls;

#[path = "klib_closure_frames_e2e/delegated_suspend_nullable_result.rs"]
mod delegated_suspend_nullable_result;

#[path = "klib_closure_frames_e2e/local_superclass_arguments.rs"]
mod local_superclass_arguments;

#[path = "klib_closure_frames_e2e/local_class_constructor_parameters.rs"]
mod local_class_constructor_parameters;

#[path = "klib_closure_frames_e2e/local_functions.rs"]
mod local_functions;

#[path = "klib_closure_frames_e2e/private_inline_members.rs"]
mod private_inline_members;

#[path = "klib_closure_frames_e2e/file_private_inherited_members.rs"]
mod file_private_inherited_members;

#[path = "klib_closure_frames_e2e/interface_static_members.rs"]
mod interface_static_members;

#[path = "klib_closure_frames_e2e/suspend_function_bodies.rs"]
mod suspend_function_bodies;

#[path = "klib_closure_frames_e2e/thread_local_objects.rs"]
mod thread_local_objects;

#[path = "klib_closure_frames_e2e/top_level_properties.rs"]
mod top_level_properties;

#[path = "klib_closure_frames_e2e/reference_array_literals.rs"]
mod reference_array_literals;

#[path = "klib_closure_frames_e2e/string_templates.rs"]
mod string_templates;

const LIBRARY: &str = include_str!("fixtures/klib_closure_frames/Library.kt");

const CONSUMER: &str = include_str!("fixtures/klib_closure_frames/Consumer.kt");

#[test]
fn serialized_bound_extension_references_preserve_receivers_and_once_only_operands() {
    let source = include_str!("box_regressions/multimodule/boundExtensionReferences.kt");
    let modules = krusty::conformance::split_modules(source).expect("the complete module graph");
    let [library, consumer] = modules.as_slice() else {
        panic!("the bound-reference graph must retain both modules");
    };
    assert_eq!(library.name, "lib");
    assert!(library.deps.is_empty());
    assert_eq!(consumer.name, "main");
    assert_eq!(consumer.deps, ["lib"]);
    assert!(modules.iter().all(|module| module.friends.is_empty()
        && module.depends_on.is_empty()
        && module.java_files.is_empty()));
    let [(library_file, library_source)] = library.files.as_slice() else {
        panic!("the complete library source must be retained");
    };
    let [(consumer_file, consumer_text)] = consumer.files.as_slice() else {
        panic!("the complete consumer source must be retained");
    };
    assert_eq!(library_file, "Library");
    assert_eq!(consumer_file, "Consumer");
    assert_official_dependency_closures_with_oracle(
        library_source,
        consumer_text,
        "SerializedBoundExtensionReference",
        &DependencyConsumer::Native,
        || {
            let dependency = common::kotlinc_lib_out(&[("Library.kt", library_source.as_str())])
                .expect("reference compiler required for the complete bound-reference library");
            assert_eq!(
                common::kotlinc_box_files_result_with_classpath(
                    &[("Consumer.kt", consumer_text.as_str())],
                    "fixture.ConsumerKt",
                    &[dependency],
                ),
                "OK"
            );
        },
    );
}

const CONSTRUCTOR_CONSUMER: &str = r#"
fun box(): String {
    val f = makeWithConstructor(40)
    return if (f() == 41 && f() == 41) "OK" else "wrong closure result"
}
"#;

#[test]
fn official_receiver_captures_preserve_values_and_once_only_inputs() {
    let library = include_str!("fixtures/klib_closure_frames/ReceiverCapture.kt");
    let consumer = include_str!("fixtures/klib_closure_frames/ReceiverCaptureConsumer.kt");
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedReceiverCapture",
        DependencyConsumer::Native,
    );
}

#[test]
fn official_inline_objects_read_their_captured_parameter_reified_type_and_lambda() {
    let library = include_str!("fixtures/klib_closure_frames/InlineObject.kt");
    let consumer = include_str!("fixtures/klib_closure_frames/InlineObjectConsumer.kt");
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedInlineObject",
        DependencyConsumer::Native,
    );
}

#[test]
fn official_dependency_closures_preserve_nested_values_and_once_only_operands() {
    assert_official_dependency_closures(
        LIBRARY,
        CONSUMER,
        "SerializedClosure",
        DependencyConsumer::Native,
    );
}

#[test]
fn dependency_top_level_callable_references_keep_declaration_identity_and_invocation() {
    let library = include_str!("fixtures/klib_closure_frames/TopLevelReferences.kt");
    let consumer = include_str!("fixtures/klib_closure_frames/TopLevelReferenceConsumer.kt");
    let dependency = common::kotlinc_lib_out(&[("Library.kt", library)])
        .expect("reference compiler required for callable-reference oracle");
    let packaged_consumer = format!("package fixture\n{consumer}");
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[("Consumer.kt", &packaged_consumer)],
            "fixture.ConsumerKt",
            &[dependency],
        ),
        "OK"
    );
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedTopLevelReference",
        DependencyConsumer::Native,
    );
}

#[test]
fn a_dependency_constructor_used_only_inside_nested_closures_is_prepared() {
    let library = include_str!("fixtures/klib_closure_frames/DependencyCalls.kt");
    // Imported class storage is an independent Native capability. Observe the actual checked
    // dependency-support IR, with Native's preparation capabilities, before target realization.
    assert_official_dependency_closures(
        library,
        CONSTRUCTOR_CONSUMER,
        "SerializedClosureDependencies",
        DependencyConsumer::ConstructorIdentity,
    );
}

#[test]
fn a_dependency_constructor_used_only_inside_nested_closures_executes() {
    assert_official_dependency_closures(
        include_str!("fixtures/klib_closure_frames/DependencyCalls.kt"),
        CONSTRUCTOR_CONSUMER,
        "ImportedClassConstructor",
        DependencyConsumer::Native,
    );
}

#[test]
fn dependency_class_initializers_run_in_order_for_each_closure_construction() {
    assert_official_dependency_closures(
        include_str!("fixtures/klib_dependency_classes/Initialized.kt"),
        include_str!("fixtures/klib_dependency_classes/InitializedConsumer.kt"),
        "ImportedClassInitialization",
        DependencyConsumer::Native,
    );
}

#[test]
fn dependency_class_storage_is_independent_of_constructor_parameters() {
    assert_official_dependency_closures(
        include_str!("fixtures/klib_dependency_classes/Initialized.kt"),
        include_str!("fixtures/klib_dependency_classes/InitializedConsumer.kt"),
        "ImportedClassLayout",
        DependencyConsumer::InitializationLayout,
    );
}

// PLATFORM-SPECIFIC: the official producer's generic constructor and callback ABI.
#[test]
fn dependency_generic_class_initializers_preserve_declared_carriers() {
    assert_official_dependency_closures(
        r#"
package fixture
class Generic<T>(seed: T, effect: (T) -> T) {
    private val stored = effect(seed)
    init { effect(seed) }
}
fun <T> construct(seed: T, effect: (T) -> T): Generic<T> = Generic(seed, effect)
"#,
        r#"
fun box(): String {
    var intCalls = 0
    construct(Int.MIN_VALUE) {
        if (it != Int.MIN_VALUE) throw IllegalStateException("Int carrier")
        intCalls++
        it
    }
    var longCalls = 0
    construct(Long.MIN_VALUE) {
        if (it != Long.MIN_VALUE) throw IllegalStateException("Long carrier")
        longCalls++
        it
    }
    var text = ""
    construct("OK") { text += it; it }
    var nullCalls = 0
    construct<String?>(null) {
        if (it != null) throw IllegalStateException("nullable carrier")
        nullCalls++
        it
    }
    return if (intCalls == 2 && longCalls == 2 && text == "OKOK" && nullCalls == 2)
        "OK" else "constructor effects"
}
"#,
        "ImportedGenericClassInitialization",
        DependencyConsumer::Native,
    );
}

#[test]
fn dependency_class_cannot_consume_same_name_source_classifier_facts() {
    let consumer = format!(
        "class BodyOnly(seed: Int) {{ val replacement: Long = seed.toLong() }}\n{CONSTRUCTOR_CONSUMER}"
    );
    assert_official_dependency_closures(
        include_str!("fixtures/klib_closure_frames/DependencyCalls.kt"),
        &consumer,
        "ImportedClassSourceCollision",
        DependencyConsumer::SourceClassifierCollision,
    );
}

#[test]
fn a_runtime_constructor_used_only_inside_nested_dependency_closures_executes() {
    let library = include_str!("fixtures/klib_closure_frames/RuntimeConstructor.kt");
    let consumer = r#"
fun box(): String {
    val f = makeWithRuntimeConstructor(40)
    return if (f() == 41 && f() == 41) "OK" else "wrong closure result"
}
"#;
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedClosureRuntimeConstructor",
        DependencyConsumer::Native,
    );
}

#[test]
fn serialized_runtime_accessor_leaves_preserve_pair_members() {
    let library = r#"package fixture
fun pickPair(pair: Pair<String, String>): String = pair.first + pair.second
"#;
    let consumer = r#"
fun box(): String = pickPair(Pair("O", "K"))
"#;
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[
                ("Library.kt", library),
                ("Consumer.kt", &format!("package fixture\n{consumer}")),
            ],
            "fixture.ConsumerKt",
            &[],
        ),
        "OK",
    );
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedPairAccessor",
        DependencyConsumer::Native,
    );
}

#[test]
fn serialized_runtime_accessor_leaves_preserve_applied_scalar_and_nullable_results() {
    let library = r#"package fixture
fun pickPairIndex(pair: Pair<Int, String?>): Int = pair.first
fun pickPairValue(pair: Pair<Int, String?>): String? = pair.second
"#;
    let consumer = r#"
fun box(): String {
    if (pickPairIndex(Pair(7, null)) != 7) return "scalar first"
    if (pickPairValue(Pair(7, null)) != null) return "nullable second"
    return pickPairValue(Pair(7, "OK")) ?: "missing second"
}
"#;
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(
            &[
                ("Library.kt", library),
                ("Consumer.kt", &format!("package fixture\n{consumer}")),
            ],
            "fixture.ConsumerKt",
            &[],
        ),
        "OK",
    );
    assert_official_dependency_closures(
        library,
        consumer,
        "SerializedAppliedPairAccessor",
        DependencyConsumer::Native,
    );
}

#[test]
fn official_dependency_constructor_roots_allocate_and_rebind_between_consumer_files() {
    if std::env::var_os("KRUSTY_KOTLIN_NATIVE").is_none() {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    }
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/dependencyConstructorAllocationExports.kt"
    ))
    .expect("the complete two-module regression");
    let [producer, consumer] = modules.as_slice() else {
        panic!("producer and consumer modules")
    };
    assert_eq!(consumer.deps, std::slice::from_ref(&producer.name));
    let [(_, library)] = producer.files.as_slice() else {
        panic!("one complete producer file")
    };
    let consumers = consumer
        .files
        .iter()
        .map(|(stem, text)| (stem.as_str(), text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        consumers.len(),
        2,
        "later source file must reuse the first allocation export"
    );
    let oracle_sources = producer
        .files
        .iter()
        .chain(&consumer.files)
        .map(|(stem, text)| (format!("{stem}.kt"), text.as_str()))
        .collect::<Vec<_>>();
    let oracle = oracle_sources
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect::<Vec<_>>();
    assert_eq!(
        common::kotlinc_box_files_result_with_classpath(&oracle, "fixture.ConsumerKt", &[]),
        "OK"
    );
    assert_official_dependency_sources(
        library,
        &consumers,
        "DependencyConstructorAllocationExports",
        &DependencyConsumer::Native,
    );
}

enum DependencyConsumer {
    Native,
    ConstructorIdentity,
    InitializationLayout,
    SourceClassifierCollision,
}

/// Observe the same common preparation Native requests without claiming its imported-class
/// storage implementation can execute the construction. Every capability is delegated to Native.
struct ConstructorIdentityProbe {
    native: krusty_native::CraneliftBackend,
    producer_module: String,
    initialization_layout: bool,
}

impl Backend for ConstructorIdentityProbe {
    type State = usize;

    fn compilation_target(&self) -> krusty::compilation_target::CompilationTarget {
        self.native.compilation_target()
    }

    fn emits_dependency_support(&self) -> bool {
        self.native.emits_dependency_support()
    }

    fn numbers_slots(&self) -> bool {
        self.native.numbers_slots()
    }

    fn realizes_bodyless_dependency_support(&self) -> bool {
        self.native.realizes_bodyless_dependency_support()
    }

    fn realizes_dependency_intrinsic(
        &self,
        operation: krusty::backend::BackendCompilerIntrinsic,
    ) -> bool {
        self.native.realizes_dependency_intrinsic(operation)
    }

    fn realizes_dependency_getter(
        &self,
        signature: krusty::backend::DependencyGetterSignature<'_>,
    ) -> bool {
        self.native.realizes_dependency_getter(signature)
    }

    fn same_module_inlining(&self) -> krusty::ir::SameModuleInlining {
        self.native.same_module_inlining()
    }

    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        count: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        use krusty::types::Ty;
        let expected = krusty::types::type_name(if self.initialization_layout {
            "fixture/Initialized"
        } else {
            "fixture/BodyOnly"
        });
        for expression in &file.ir.exprs {
            let krusty::ir::IrExpr::New {
                internal,
                external_target,
                ..
            } = expression
            else {
                continue;
            };
            if *internal != expected {
                continue;
            }
            assert_eq!(file.kind, CheckedIrUnitKind::DependencySupport);
            let fact = file
                .callables
                .callable(external_target.expect("prepared constructor handle"))
                .expect("authenticated constructor facts");
            assert_eq!(
                fact.kind,
                krusty::libraries::ExternalCallableKind::Constructor
            );
            assert_eq!(
                fact.declaration_owner,
                Some(krusty::types::SemanticCallableOwner::Classifier(expected))
            );
            let params = if self.initialization_layout {
                vec![Ty::Int, Ty::fun(vec![Ty::Int], Ty::Int)]
            } else {
                vec![Ty::Int]
            };
            assert_eq!(fact.params, params);
            let identity = fact
                .dependency_callable
                .as_ref()
                .expect("producer-owned constructor identity");
            assert_eq!(identity.module, self.producer_module);
            assert_eq!(
                fact.declaration_signature.as_ref(),
                Some(&identity.declaration)
            );
            if self.initialization_layout {
                let class = &file.ir.classes[file.ir.class_id_by_name(expected).unwrap() as usize];
                assert_eq!(
                    class
                        .fields
                        .iter()
                        .map(|field| (field.name.as_str(), field.ty))
                        .collect::<Vec<_>>(),
                    vec![("first", Ty::Int), ("tag", Ty::String), ("second", Ty::Int)]
                );
                assert_eq!(
                    class
                        .ctor_args
                        .iter()
                        .map(|arg| (arg.ty, arg.is_field, arg.field_index))
                        .collect::<Vec<_>>(),
                    params
                        .iter()
                        .map(|ty| (*ty, false, None))
                        .collect::<Vec<_>>()
                );
                assert!(class.explicit_param_stores);
                assert_eq!(class.ctor_param_count, 0);
            }
            *count += 1;
        }
        Vec::new()
    }

    fn finalize(&self, count: Self::State, _module_name: &str) -> Vec<Artifact> {
        assert_eq!(count, 1, "one reached nested constructor implementation");
        Vec::new()
    }
}

fn assert_official_dependency_closures(
    library_source: &str,
    consumer: &str,
    fixture_name: &str,
    purpose: DependencyConsumer,
) {
    let consumer_text = format!("package fixture\n{consumer}");
    assert_official_dependency_closures_with_oracle(
        library_source,
        &consumer_text,
        fixture_name,
        &purpose,
        || {
            // Establish the portable source behavior before executing a Native dependency consumer.
            // kotlinc compiles the dependency and its consumer as separate modules: the runtime
            // answer every krusty lane must reproduce.
            let dependency = common::kotlinc_lib_out(&[("Library.kt", library_source)])
                .expect("reference compiler required for the dependency consumer oracle");
            assert_eq!(
                common::kotlinc_box_files_result_with_classpath(
                    &[("Consumer.kt", &consumer_text)],
                    "fixture.ConsumerKt",
                    &[dependency],
                ),
                "OK",
                "{fixture_name}: unexpected kotlinc result"
            );
            // Different modules with equal classifier names are not a source redeclaration, so
            // only the other consumers also run as one krusty source module.
            if !matches!(purpose, DependencyConsumer::SourceClassifierCollision) {
                common::expect_box_ok_with_stdlib(
                    &format!("{library_source}\n{consumer}"),
                    &format!("{fixture_name}Oracle"),
                );
            }
        },
    );
}

fn assert_official_dependency_closures_with_oracle(
    library_source: &str,
    consumer_text: &str,
    fixture_name: &str,
    purpose: &DependencyConsumer,
    oracle: impl FnOnce(),
) {
    let Some(_) = std::env::var_os("KRUSTY_KOTLIN_NATIVE") else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    oracle();
    assert_official_dependency_sources(
        library_source,
        &[("Consumer", consumer_text)],
        fixture_name,
        purpose,
    );
}

/// Import only the official producer; each complete consumer file is emitted in the same session.
fn assert_official_dependency_sources(
    library_source: &str,
    consumers: &[(&str, &str)],
    fixture_name: &str,
    purpose: &DependencyConsumer,
) {
    assert_official_dependency_sources_produced_with(
        library_source,
        &[],
        consumers,
        fixture_name,
        purpose,
    );
}

/// [`assert_official_dependency_sources`] with a library the official producer compiles under
/// `producer_options`, such as one whose first stage keeps its own inline calls as calls.
fn assert_official_dependency_sources_produced_with(
    library_source: &str,
    producer_options: &[&str],
    consumers: &[(&str, &str)],
    fixture_name: &str,
    purpose: &DependencyConsumer,
) {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE")
        .map(std::path::PathBuf::from)
        .expect("the caller requires an official Native distribution");
    let work = common::scratch_dir().expect("allocate serialized closure producer directory");
    let source = work.join("Frames.kt");
    std::fs::write(&source, library_source).unwrap();
    let library = work.join("frames");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(producer_options)
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("run exact Native KLIB producer");
    assert!(
        output.status.success(),
        "producer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = krusty::klib::KlibArchive::open(&library)
        .unwrap()
        .manifest()
        .unwrap();
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read official serialized closure declarations");
    let inputs = consumers
        .iter()
        .map(|(stem, text)| krusty::source::SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "consumer",
        ),
        &mut diags,
    );
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let stems = consumers
        .iter()
        .map(|(stem, _)| (*stem).to_owned())
        .collect::<Vec<_>>();
    let artifacts = match purpose {
        DependencyConsumer::Native | DependencyConsumer::SourceClassifierCollision => {
            krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
        }
        DependencyConsumer::ConstructorIdentity | DependencyConsumer::InitializationLayout => {
            krusty::compiler::emit_analyzed(
                analysis,
                &stems,
                &ConstructorIdentityProbe {
                    native: backend,
                    producer_module: manifest.unique_name().unwrap().to_owned(),
                    initialization_layout: matches!(
                        purpose,
                        DependencyConsumer::InitializationLayout
                    ),
                },
                &mut diags,
            )
        }
    };
    if matches!(purpose, DependencyConsumer::SourceClassifierCollision) {
        assert_eq!(
            diags.diags.iter().map(|diag| (
                diag.file, diag.span, diag.editor_span, diag.severity, diag.name,
                diag.kind, diag.identity, diag.msg.as_str(),
            )).collect::<Vec<_>>(),
            vec![(
                0, krusty::diag::Span::new(0, 0), None, krusty::diag::Severity::Error, None,
                krusty::diag::DiagnosticKind::Compiler, None,
                "cannot materialize a dependency class that collides with a current-module classifier",
            )]
        );
        assert!(artifacts.is_empty());
        std::fs::remove_dir_all(work).unwrap();
        return;
    }
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    if matches!(
        purpose,
        DependencyConsumer::ConstructorIdentity | DependencyConsumer::InitializationLayout
    ) {
        assert!(artifacts.is_empty());
        std::fs::remove_dir_all(work).unwrap();
        return;
    }
    let objects = artifacts
        .into_iter()
        .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(
        &image,
        &format!("{fixture_name}Consumer"),
        &[],
        &[],
    )
    .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME)
    );
    assert_eq!(output.stderr, Vec::<u8>::new());
    std::fs::remove_dir_all(work).unwrap();
}
