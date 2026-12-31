//! A module's IR built in the real host, checked against kotlinc's own: one IR plugin dumps
//! the module under kotlinc from source and under the host from krusty's IR, and the dumps must be
//! the same. Ignored by default because it downloads; CI runs it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use krusty_plugin_api::ir::{
    AnnotationIr, BodyIr, CallIr, CallOrigin, CallableIdentity, CallableKind, Callee, ClassIr,
    ClassKind, ClassName, Classifier, Constant, ConstructorIr, ExpressionIr, ExpressionKind,
    FileIr, FunctionExpressionIr, FunctionIr, LoopBodyIr, LoopIr, Modality, ModuleIr, ParameterIr,
    PropertyIr, Span, StatementIr, TypeArgument, TypeIdentity, ValueId, VariableIr, Visibility,
};
use krusty_plugin_api::ModuleIrPlugin;
use krusty_plugin_host::{Host, HostError, HostRuntime, SessionRequest};

use super::{power_assert_support, support};
use support::{kotlinc, runtime, start};

fn calls_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Calls.kt"
        )
    });
    &PATH
}

fn discarded_results_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/DiscardedResults.kt"
        )
    });
    &PATH
}

fn loops_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Loops.kt"
        )
    });
    &PATH
}

fn updates_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Updates.kt"
        )
    });
    &PATH
}

fn property_updates_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PropertyUpdates.kt"
        )
    });
    &PATH
}
fn properties_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Properties.kt"
        )
    });
    &PATH
}
fn writes_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Writes.kt"
        )
    });
    &PATH
}
fn holder_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/setter/Holder.kt"
        )
    });
    &PATH
}
fn members_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Members.kt"
        )
    });
    &PATH
}

fn constructors_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Constructors.kt"
        )
    });
    &PATH
}

fn nested_classes_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/NestedClasses.kt"
        )
    });
    &PATH
}

fn supertypes_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Supertypes.kt"
        )
    });
    &PATH
}

fn abstract_properties_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/AbstractProperties.kt"
        )
    });
    &PATH
}

fn power_assert_type_operators_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertTypeOperators.kt"
        )
    });
    &PATH
}

fn power_assert_containment_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertContainment.kt"
        )
    });
    &PATH
}

fn containment_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Containment.kt"
        )
    });
    &PATH
}

fn type_operators_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/TypeOperators.kt"
        )
    });
    &PATH
}

fn whens_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Whens.kt"
        )
    });
    &PATH
}

fn constants_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Constants.kt"
        )
    });
    &PATH
}

fn modalities_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Modalities.kt"
        )
    });
    &PATH
}

fn defaults_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Defaults.kt"
        )
    });
    &PATH
}

fn secondary_constructors_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/SecondaryConstructors.kt"
        )
    });
    &PATH
}

fn initializer_blocks_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/InitializerBlocks.kt"
        )
    });
    &PATH
}

fn platform_types_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PlatformTypes.kt"
        )
    });
    &PATH
}

fn platform_narrowing_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PlatformNarrowing.kt"
        )
    });
    &PATH
}

fn field_writes_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/FieldWrites.kt"
        )
    });
    &PATH
}

fn enum_entries_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/EnumEntries.kt"
        )
    });
    &PATH
}

fn annotations_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Annotations.kt"
        )
    });
    &PATH
}

fn library_constructors_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/LibraryConstructors.kt"
        )
    });
    &PATH
}

fn initializers_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Initializers.kt"
        )
    });
    &PATH
}

fn accesses_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Accesses.kt"
        )
    });
    &PATH
}
fn sample_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Sample.kt"
        )
    });
    &PATH
}
fn power_assert_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssert.kt"
        )
    });
    &PATH
}
fn class_and_object_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/ClassAndObject.kt"
        )
    });
    &PATH
}
fn power_assert_class_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertClass.kt"
        )
    });
    &PATH
}
fn power_assert_supertypes_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertSupertypes.kt"
        )
    });
    &PATH
}
fn arithmetic_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/Arithmetic.kt"
        )
    });
    &PATH
}
fn power_assert_arithmetic_source_path() -> &'static str {
    static PATH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            "{}{}",
            krusty::toolchain::checkout_root(),
            "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertArithmetic.kt"
        )
    });
    &PATH
}

fn stdlib(runtime: &HostRuntime) -> PathBuf {
    runtime
        .compiler_classpath
        .iter()
        .find(|jar| jar.ends_with(format!("kotlin-stdlib-{}.jar", support::kotlin_version())))
        .unwrap()
        .clone()
}

fn temporary(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-host-{name}-{}", std::process::id()))
}

/// The dump plugin's classes, with the services kotlinc's `-Xplugin` finds it by, in a directory.
fn dump_plugin(runtime: &HostRuntime) -> PathBuf {
    static PLUGIN: OnceLock<PathBuf> = OnceLock::new();
    PLUGIN
        .get_or_init(|| fixture_plugin(runtime, "dump", "dump/DumpIr.kt", "fixture.dump.Dump"))
        .clone()
}

/// The rewrite plugin's classes, which change the module they run over.
fn rewrite_plugin(runtime: &HostRuntime) -> PathBuf {
    static PLUGIN: OnceLock<PathBuf> = OnceLock::new();
    PLUGIN
        .get_or_init(|| {
            fixture_plugin(
                runtime,
                "rewrite",
                "rewrite/RewriteIr.kt",
                "fixture.rewrite.Rewrite",
            )
        })
        .clone()
}

/// The fixture plugin `source` (under the host's test fixtures) compiled into a directory, with the
/// services kotlinc's `-Xplugin` finds `<prefix>Options` and `<prefix>Registrar` by.
fn fixture_plugin(runtime: &HostRuntime, name: &str, source: &str, prefix: &str) -> PathBuf {
    let plugin = temporary(&format!("{name}-plugin"));
    let _ = std::fs::remove_dir_all(&plugin);
    let source = Path::new(krusty::toolchain::checkout_root())
        .join("crates/krusty-plugin-host/tests/fixtures")
        .join(source);
    kotlinc(
        runtime,
        &runtime.compiler_classpath,
        &plugin,
        &[source.as_ref()],
        &[],
    );
    let services = plugin.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    for (service, class) in [
        ("CommandLineProcessor", "Options"),
        ("CompilerPluginRegistrar", "Registrar"),
    ] {
        std::fs::write(
            services.join(format!("org.jetbrains.kotlin.compiler.plugin.{service}")),
            format!("{prefix}{class}"),
        )
        .unwrap();
    }
    plugin
}

fn dump_option(out: &Path) -> String {
    format!("plugin:fixture.dump:out={}", out.display())
}

/// What the dump plugin writes when kotlinc compiles `source` itself.
fn kotlinc_dump(runtime: &HostRuntime, source: &str) -> String {
    kotlinc_dump_over(runtime, source, &[])
}

/// [`kotlinc_dump`] with `libraries` on the classpath beside the stdlib.
fn kotlinc_dump_over(runtime: &HostRuntime, source: &str, libraries: &[PathBuf]) -> String {
    let stem = Path::new(source).file_stem().unwrap().to_string_lossy();
    let out = temporary(&format!("kotlinc-dump-{stem}.txt"));
    let classes = temporary(&format!("kotlinc-dump-classes-{stem}"));
    let plugin = format!("-Xplugin={}", dump_plugin(runtime).display());
    let option = dump_option(&out);
    let mut classpath = vec![stdlib(runtime)];
    classpath.extend_from_slice(libraries);
    kotlinc(
        runtime,
        &classpath,
        &classes,
        &[source.as_ref()],
        &[OsStr::new(&plugin), OsStr::new("-P"), OsStr::new(&option)],
    );
    std::fs::read_to_string(out).unwrap()
}

/// A host with the dump plugin loaded, writing to `out`, and a session open over the stdlib.
fn host_with_dump(runtime: &HostRuntime, out: &Path) -> Host {
    host_with(runtime, &[dump_plugin(runtime)], &[dump_option(out)])
}

/// A host with the plugin classpath `plugins` loaded with `options`, and a session open over the
/// stdlib.
fn host_with(runtime: &HostRuntime, plugins: &[PathBuf], options: &[String]) -> Host {
    host_with_libraries(runtime, plugins, options, &[])
}

/// [`host_with`] with `libraries` on the session's classpath beside the stdlib.
fn host_with_libraries(
    runtime: &HostRuntime,
    plugins: &[PathBuf],
    options: &[String],
    libraries: &[PathBuf],
) -> Host {
    let (_, env) = support::runtime();
    let mut host = start(runtime, &env);
    let entries: Vec<String> = plugins
        .iter()
        .map(|plugin| plugin.display().to_string())
        .collect();
    host.load(&entries, options)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut classpath = vec![stdlib(runtime)];
    classpath.extend_from_slice(libraries);
    host.open_session(&SessionRequest {
        classpath,
        jdk_home: runtime.java_home.clone(),
        module_name: "main".into(),
        language_version: "2.4".into(),
        api_version: "2.4".into(),
        jvm_target: "1.8".into(),
    })
    .unwrap_or_else(|error| panic!("{error}"));
    host
}

fn kotlin(name: &str, nullable: bool) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec![name.into()],
            },
            arguments: Vec::new(),
        },
        nullable,
        annotations: Vec::new(),
    }
}

fn span(start: i32, end: i32) -> Span {
    Span { start, end }
}

fn expression(start: i32, end: i32, kind: ExpressionKind) -> ExpressionIr {
    ExpressionIr {
        span: span(start, end),
        kind,
    }
}

fn get(start: i32, end: i32, value: u32) -> Option<ExpressionIr> {
    Some(expression(
        start,
        end,
        ExpressionKind::GetValue(ValueId(value)),
    ))
}

fn int(start: i32, end: i32, value: i32) -> ExpressionIr {
    expression(start, end, ExpressionKind::Constant(Constant::Int(value)))
}

fn parameter(start: i32, end: i32, name: &str, ty: TypeIdentity) -> ParameterIr {
    ParameterIr {
        span: span(start, end),
        name: name.into(),
        ty,
        annotations: Vec::new(),
        default: None,
    }
}

/// `tests/fixtures/module_ir/Sample.kt` as krusty spells its IR, with kotlinc's offsets.
fn sample() -> ModuleIr {
    let twice = FunctionIr {
        span: span(16, 77),
        name: "twice".into(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        is_operator: false,
        is_infix: false,
        generated_by: None,
        parameters: vec![parameter(26, 32, "x", kotlin("Int", false))],
        return_type: kotlin("Int", false),
        annotations: Vec::new(),
        body: Some(BodyIr {
            span: span(39, 77),
            statements: vec![
                StatementIr::Variable(VariableIr {
                    span: span(45, 54),
                    name: "y".into(),
                    ty: kotlin("Int", false),
                    mutable: false,
                    temporary: false,
                    initializer: get(53, 54, 0),
                }),
                StatementIr::Expression(expression(
                    59,
                    75,
                    ExpressionKind::Return(Box::new(expression(
                        66,
                        75,
                        ExpressionKind::Call(Box::new(CallIr {
                            callee: Callee::Module {
                                file: 0,
                                function: 1,
                            },
                            origin: CallOrigin::None,
                            ty: kotlin("Int", false),
                            type_arguments: Vec::new(),
                            arguments: vec![get(70, 71, 1), get(73, 74, 1)],
                        })),
                    ))),
                )),
            ],
        }),
    };
    let add = FunctionIr {
        span: span(79, 111),
        name: "add".into(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        is_operator: false,
        is_infix: false,
        generated_by: None,
        parameters: vec![
            parameter(87, 93, "a", kotlin("Int", false)),
            parameter(95, 101, "b", kotlin("Int", false)),
        ],
        return_type: kotlin("Int", false),
        // An expression body: kotlinc returns its expression from a block body at its end.
        annotations: Vec::new(),
        body: Some(BodyIr {
            span: span(110, 111),
            statements: vec![StatementIr::Expression(expression(
                111,
                111,
                ExpressionKind::Return(Box::new(get(110, 111, 0).unwrap())),
            ))],
        }),
    };
    let println = CallableIdentity {
        kind: CallableKind::Function {
            name: "println".into(),
        },
        package: "kotlin.io".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin("Any", true)],
    };
    let greet = FunctionIr {
        span: span(113, 182),
        name: "greet".into(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        is_operator: false,
        is_infix: false,
        generated_by: None,
        parameters: vec![parameter(123, 135, "name", kotlin("String", false))],
        return_type: kotlin("Unit", false),
        annotations: Vec::new(),
        body: Some(BodyIr {
            span: span(137, 182),
            statements: vec![
                StatementIr::Expression(expression(
                    143,
                    156,
                    ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::External(Box::new(println)),
                        origin: CallOrigin::None,
                        ty: kotlin("Unit", false),
                        type_arguments: Vec::new(),
                        arguments: vec![get(151, 155, 0)],
                    })),
                )),
                StatementIr::Variable(VariableIr {
                    span: span(161, 170),
                    name: "n".into(),
                    ty: kotlin("Int", false),
                    mutable: true,
                    temporary: false,
                    initializer: Some(int(169, 170, 1)),
                }),
                StatementIr::Expression(expression(
                    175,
                    180,
                    ExpressionKind::SetValue {
                        value: ValueId(1),
                        to: Box::new(int(179, 180, 2)),
                        origin: None,
                    },
                )),
            ],
        }),
    };
    ModuleIr {
        files: vec![FileIr {
            path: sample_path().into(),
            package: "sample".into(),
            text: std::fs::read_to_string(sample_path()).unwrap(),
            functions: vec![twice, add, greet],
            properties: Vec::new(),
            classes: Vec::new(),
        }],
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_builds_a_modules_ir_as_kotlinc_builds_it_from_source() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, sample_path());
    let out = temporary("host-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    // The dump plugin changes nothing, so the host returns the module it was sent.
    assert_eq!(returned, sample());
}

/// `tests/fixtures/module_ir/Members.kt` as krusty spells its IR, with kotlinc's offsets.
fn members() -> ModuleIr {
    let property = |(start, end): (i32, i32),
                    accessors_end: i32,
                    name: &str,
                    mutable: bool,
                    ty: &str,
                    initializer: ExpressionIr| PropertyIr {
        annotations: Vec::new(),
        field_annotations: Vec::new(),
        getter_annotations: Vec::new(),
        setter_annotations: Vec::new(),
        span: span(start, end),
        accessors: span(start, accessors_end),
        name: name.into(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        mutable,
        constant: false,
        ty: kotlin(ty, false),
        initializer: Some(initializer),
    };
    let string = |start: i32, end: i32, value: &str| {
        expression(
            start,
            end,
            ExpressionKind::Constant(Constant::String(value.into())),
        )
    };
    let function_of_int = TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec!["Function0".into()],
            },
            arguments: vec![TypeArgument::Invariant(kotlin("Int", false))],
        },
        nullable: false,
        annotations: Vec::new(),
    };
    let maker = PropertyIr {
        annotations: Vec::new(),
        field_annotations: Vec::new(),
        getter_annotations: Vec::new(),
        setter_annotations: Vec::new(),
        span: span(136, 164),
        accessors: span(136, 156),
        name: "maker".into(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        mutable: false,
        constant: false,
        ty: function_of_int.clone(),
        initializer: Some(expression(
            159,
            164,
            ExpressionKind::FunctionExpression(Box::new(FunctionExpressionIr {
                ty: function_of_int,
                function_span: span(159, 164),
                parameters: Vec::new(),
                return_type: kotlin("Int", false),
                body: BodyIr {
                    span: span(161, 162),
                    statements: vec![StatementIr::Expression(expression(
                        162,
                        162,
                        ExpressionKind::Return(Box::new(int(161, 162, 3))),
                    ))],
                },
            })),
        )),
    };
    ModuleIr {
        files: vec![FileIr {
            path: members_path().into(),
            package: "members".into(),
            text: std::fs::read_to_string(members_path()).unwrap(),
            functions: Vec::new(),
            properties: vec![
                property(
                    (17, 44),
                    37,
                    "greeting",
                    false,
                    "String",
                    string(40, 44, "hi"),
                ),
                property((46, 66), 62, "counter", true, "Int", int(65, 66, 1)),
                maker,
            ],
            classes: vec![ClassIr {
                span: span(68, 134),
                name: "Holder".into(),
                outer: None,
                companion: false,
                kind: ClassKind::Class,
                visibility: Visibility::Public,
                modality: Modality::Final,
                super_types: vec![kotlin("Any", false)],
                annotations: Vec::new(),
                constructor: Some(ConstructorIr {
                    span: span(68, 134),
                    visibility: Visibility::Public,
                    parameters: Vec::new(),
                    annotations: Vec::new(),
                }),
                secondary_constructors: Vec::new(),
                initializers: Vec::new(),
                functions: Vec::new(),
                properties: vec![
                    property(
                        (87, 109),
                        103,
                        "name",
                        false,
                        "String",
                        string(106, 109, "x"),
                    ),
                    property((114, 132), 128, "count", true, "Int", int(131, 132, 2)),
                ],
            }],
        }],
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_builds_and_returns_properties_as_kotlinc_builds_them() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, members_path());
    let out = temporary("host-members-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&members())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, members());
}

/// `sample()` as the rewrite plugin leaves it: each Int constant one more, and each function
/// starting with a call of `println` with its name, made without a source position.
fn rewritten_sample() -> ModuleIr {
    let println = CallableIdentity {
        kind: CallableKind::Function {
            name: "println".into(),
        },
        package: "kotlin.io".into(),
        classes: Vec::new(),
        type_parameters: 0,
        context_parameters: Vec::new(),
        extension_receiver: None,
        value_parameters: vec![kotlin("Any", true)],
    };
    let mut module = sample();
    for function in &mut module.files[0].functions {
        let name = ExpressionIr {
            span: Span::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::String(function.name.clone())),
        };
        function.body.as_mut().unwrap().statements.insert(
            0,
            StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::External(Box::new(println.clone())),
                    origin: CallOrigin::None,
                    ty: kotlin("Unit", false),
                    type_arguments: Vec::new(),
                    arguments: vec![Some(name)],
                })),
            }),
        );
    }
    let greet = &mut module.files[0].functions[2];
    let StatementIr::Variable(n) = &mut greet.body.as_mut().unwrap().statements[2] else {
        unreachable!()
    };
    n.initializer = Some(int(169, 170, 2));
    let StatementIr::Expression(set) = &mut greet.body.as_mut().unwrap().statements[3] else {
        unreachable!()
    };
    set.kind = ExpressionKind::SetValue {
        value: ValueId(1),
        to: Box::new(int(179, 180, 3)),
        origin: None,
    };
    module
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_returns_the_module_its_plugins_leave() {
    let (runtime, _) = runtime();
    let mut host = host_with(&runtime, &[rewrite_plugin(&runtime)], &[]);
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(returned, rewritten_sample());
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_is_a_module_ir_plugin_that_returns_the_module_its_plugins_leave() {
    let (runtime, _) = runtime();
    let mut host = host_with(&runtime, &[rewrite_plugin(&runtime)], &[]);
    let plugin: &mut dyn ModuleIrPlugin = &mut host;
    let returned = plugin
        .transform(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(returned, rewritten_sample());
}

/// IR a plugin leaves that the plugin IR cannot carry back refuses the module by what it is, rather
/// than returning the module without it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn ir_a_plugin_leaves_that_the_plugin_ir_does_not_cover_refuses_the_module() {
    assert_eq!(
        rewrite_refusal("uncovered"),
        "a plugin produced an expression, which krusty's plugin IR does not cover yet: GET_CLASS type=kotlin.Any"
    );
}

/// A loop a plugin adds comes back as one.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_loop_a_plugin_adds_comes_back() {
    let (runtime, _) = runtime();
    let mut host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=loop".to_string()],
    );
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let StatementIr::Expression(added) = &returned.files[0].functions[0]
        .body
        .as_ref()
        .unwrap()
        .statements[0]
    else {
        panic!("the plugin adds a loop first");
    };
    assert_eq!(
        added.kind,
        ExpressionKind::Loop(Box::new(LoopIr {
            post_test: false,
            label: None,
            condition: ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::Constant(Constant::Boolean(false)),
            },
            body: LoopBodyIr::Empty,
        }))
    );
}

/// A parameter default a plugin adds comes back on its parameter.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_parameter_default_a_plugin_adds_comes_back_on_its_parameter() {
    let (runtime, _) = runtime();
    let mut host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=default".to_string()],
    );
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        returned.files[0].functions[0].parameters[0].default,
        Some(ExpressionIr {
            span: Span::UNDEFINED,
            kind: ExpressionKind::Constant(Constant::Int(0)),
        })
    );
}

/// A call of a property's getter a plugin adds comes back as a call that names the property.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_property_getter_call_a_plugin_adds_comes_back_naming_the_property() {
    let (runtime, _) = runtime();
    let mut host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=accessor".to_string()],
    );
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let StatementIr::Expression(read) = &returned.files[0].functions[0]
        .body
        .as_ref()
        .unwrap()
        .statements[0]
    else {
        panic!("the plugin's read comes first");
    };
    let ExpressionKind::Call(call) = &read.kind else {
        panic!("a call: {read:?}");
    };
    assert_eq!(
        call.callee,
        Callee::External(Box::new(CallableIdentity {
            kind: CallableKind::Property {
                name: "length".into()
            },
            package: "kotlin".into(),
            classes: vec!["String".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        }))
    );
    assert_eq!(call.arguments.len(), 1);
}

/// Property accessor calls and `when` branches rewritten by a plugin round-trip back through the
/// host without losing their structure.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn property_accessor_and_branch_rewrites_round_trip_through_the_host() {
    let (runtime, _) = runtime();
    let mut accessor_host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=accessor".into()],
    );
    let returned_accessor = accessor_host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let StatementIr::Expression(expr) = &returned_accessor.files[0].functions[0]
        .body
        .as_ref()
        .unwrap()
        .statements[0]
    else {
        panic!("expected rewritten property read statement");
    };
    let ExpressionKind::Call(call) = &expr.kind else {
        panic!("expected call expression, got {:?}", expr.kind);
    };
    let Callee::External(identity) = &call.callee else {
        panic!("expected external property callee");
    };
    assert_eq!(
        identity.kind,
        CallableKind::Property {
            name: "length".into(),
        }
    );

    let mut branch_host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=branch".into()],
    );
    let returned_branch = branch_host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let StatementIr::Expression(ret_stmt) = &returned_branch.files[0].functions[0]
        .body
        .as_ref()
        .unwrap()
        .statements[2]
    else {
        panic!("expected rewritten return statement");
    };
    let ExpressionKind::Return(inner) = &ret_stmt.kind else {
        panic!("expected return expression");
    };
    assert!(matches!(inner.kind, ExpressionKind::When(_)));
}

/// The plugin IR's function has no modifiers, so a plugin that adds one is refused rather than
/// returned without it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_function_modifier_a_plugin_adds_refuses_the_module() {
    assert_eq!(
        rewrite_refusal("inline"),
        "a plugin produced a function with the inline modifier, which krusty's plugin IR does not cover yet: FUN name:twice visibility:public modality:FINAL <> (x:kotlin.Int) returnType:kotlin.Int [inline]"
    );
}

/// An annotation a plugin adds to a function comes back on it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn an_annotation_a_plugin_adds_comes_back_on_its_function() {
    let (runtime, _) = runtime();
    let mut host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &["plugin:fixture.rewrite:mode=annotated".to_string()],
    );
    let returned = host
        .generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    let published = vec![AnnotationIr {
        class: ClassName {
            package: "kotlin".into(),
            classes: vec!["PublishedApi".into()],
        },
        arguments: Vec::new(),
    }];
    let annotations: Vec<(&str, &Vec<AnnotationIr>)> = returned.files[0]
        .functions
        .iter()
        .map(|function| (function.name.as_str(), &function.annotations))
        .collect();
    assert_eq!(
        annotations,
        [
            ("twice", &published),
            ("add", &published),
            ("greet", &published),
        ]
    );
}

/// A type annotation travels as its class alone, so one with an argument is refused rather than
/// returned as the same annotation with another argument.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_type_annotation_argument_a_plugin_adds_refuses_the_module() {
    assert_eq!(
        rewrite_refusal("typeannotation"),
        "krusty's plugin IR does not cover the type annotation CONSTRUCTOR_CALL 'public constructor <init> (suppress: kotlin.Boolean) [primary] declared in kotlin.jvm.JvmSuppressWildcards' type=kotlin.jvm.JvmSuppressWildcards origin=null yet"
    );
}

/// The wire carries UTF-8, so a string constant with an unpaired surrogate is refused rather than
/// returned as a different string.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_string_with_an_unpaired_surrogate_a_plugin_adds_refuses_the_module() {
    assert_eq!(
        rewrite_refusal("surrogate"),
        "a plugin produced a string constant with an unpaired surrogate, which krusty's plugin IR does not cover yet: CONST String type=kotlin.String value=\"\\uD800\""
    );
}

/// A default accessor's body is not sent, so one a plugin changes is refused rather than returned
/// as the plain field read or write.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn an_accessor_body_a_plugin_changes_refuses_the_module() {
    assert_eq!(
        rewrite_refusal_of("getter", &members()),
        "a plugin produced an accessor other than the default one, which krusty's plugin IR does not cover yet: FUN DEFAULT_PROPERTY_ACCESSOR name:<get-greeting> visibility:public modality:FINAL <> () returnType:kotlin.String"
    );
    assert_eq!(
        rewrite_refusal_of("setter", &members()),
        "a plugin produced an accessor other than the default one, which krusty's plugin IR does not cover yet: FUN DEFAULT_PROPERTY_ACCESSOR name:<set-counter> visibility:public modality:FINAL <> (<set-?>:kotlin.Int) returnType:kotlin.Unit"
    );
}

/// The message the host refuses the sample's module with under the rewrite plugin in `mode`.
fn rewrite_refusal(mode: &str) -> String {
    rewrite_refusal_of(mode, &sample())
}

/// The message the host refuses `module` with under the rewrite plugin in `mode`.
fn rewrite_refusal_of(mode: &str, module: &ModuleIr) -> String {
    let (runtime, _) = runtime();
    let mut host = host_with(
        &runtime,
        &[rewrite_plugin(&runtime)],
        &[format!("plugin:fixture.rewrite:mode={mode}")],
    );
    match host.generate(module).unwrap_err() {
        HostError::Plugin { message } => message,
        other => panic!("mode={mode}: {other:?}"),
    }
}

/// `source`'s plugin IR as krusty's compiler builds it, against the stdlib and the session's JDK.
fn krusty_ir(runtime: &HostRuntime, source: &str) -> ModuleIr {
    krusty_ir_over(runtime, source, &[])
}

/// [`krusty_ir`] with `libraries` on the classpath beside the stdlib.
fn krusty_ir_over(runtime: &HostRuntime, source: &str, libraries: &[PathBuf]) -> ModuleIr {
    let (module, diags) = krusty_ir_at(runtime, source, &[source.to_string()], libraries);
    let messages: Vec<String> = diags.diags.iter().map(|diag| diag.msg.clone()).collect();
    module.unwrap_or_else(|| panic!("krusty refused {source}: {messages:?}"))
}

/// krusty's IR of `source`, analyzed alone, with `paths` as the inputs' paths.
fn krusty_ir_at(
    runtime: &HostRuntime,
    source: &str,
    paths: &[String],
    libraries: &[PathBuf],
) -> (Option<ModuleIr>, krusty::diag::DiagSink) {
    let text = std::fs::read_to_string(source).unwrap();
    let mut diags = krusty::diag::DiagSink::new();
    let stem = Path::new(source)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let inputs = [krusty::source::SourceInput::kotlin(&text).with_file_stem(&stem)];
    let stems = [stem.clone()];
    let jdk = runtime.java_home.join("lib/modules");
    assert!(
        jdk.is_file(),
        "{} is not a JDK's module image",
        jdk.display()
    );
    let mut entries = vec![stdlib(runtime), jdk];
    entries.extend_from_slice(libraries);
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(entries));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath).expect("the JVM provider"),
    );
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(platform),
        &krusty::features::Session::from(
            krusty::features::LangFeatures::from_source_in_environment(&text),
        ),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diags,
    );
    let module = krusty::plugin_ir::plugin_module_ir(analysis, &stems, paths, &mut diags);
    (module, diags)
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_kotlinc_builds_from_source() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, sample_path());
    assert_eq!(module, sample());
    let expected = kotlinc_dump(&runtime, sample_path());
    let out = temporary("krusty-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

/// A module's properties with their initializers, as kotlinc's IR has them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_properties_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, initializers_path());
    let expected = kotlinc_dump(&runtime, initializers_path());
    let out = temporary("krusty-initializers-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Primary constructors with their parameters, the properties `val` and `var` ones declare, and
/// initializers that read plain ones, as kotlinc's IR has them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_primary_constructors_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, constructors_path());
    let expected = kotlinc_dump(&runtime, constructors_path());
    let out = temporary("krusty-constructors-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Nested classes, nested objects and interfaces, and companion objects with their members, as
/// kotlinc's IR has them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_nested_classes_and_companions_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, nested_classes_path());
    let expected = kotlinc_dump(&runtime, nested_classes_path());
    let out = temporary("krusty-nested-classes-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Open and abstract functions of classes and interfaces, the abstract ones without a body, as
/// kotlinc's IR has them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_open_and_abstract_functions_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, modalities_path());
    let expected = kotlinc_dump(&runtime, modalities_path());
    let out = temporary("krusty-modalities-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Interfaces of the module and of its classpath, and the members that override theirs: krusty sends
/// the supertypes, and the host adds the fake overrides kotlinc's IR has.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_interface_supertypes_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, supertypes_path());
    let expected = kotlinc_dump(&runtime, supertypes_path());
    let out = temporary("krusty-supertypes-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A superclass's constructor is called by the class's own, which the plugin IR does not carry.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_refuses_a_superclass() {
    let (runtime, _) = runtime();
    let source = temporary("krusty-superclass.kt");
    std::fs::write(&source, "open class Base\n\nclass Derived : Base()\n").unwrap();
    let source = source.to_string_lossy().into_owned();
    let (module, diags) = krusty_ir_at(&runtime, &source, std::slice::from_ref(&source), &[]);
    assert_eq!(module, None);
    let messages: Vec<&str> = diags.diags.iter().map(|diag| diag.msg.as_str()).collect();
    assert_eq!(
        messages,
        ["compiler plugins cannot run on this code yet: krusty's plugin IR does not cover the superclass of `Derived`"]
    );
}

/// Abstract, open and overridden properties, and the calls of their accessors, inherited ones
/// included.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_abstract_properties_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, abstract_properties_path());
    let expected = kotlinc_dump(&runtime, abstract_properties_path());
    let out = temporary("krusty-abstract-properties-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_rewrites_type_operators_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_type_operators_path(),
        "PowerAssertTypeOperators",
        "powerassert.PowerAssertTypeOperatorsKt",
        &["\nmyAssert(value is String && value.length > 3)\n"],
        str::to_string,
    );
}

/// `is`, `!is`, `as`, `as?` and the reads they narrow.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_type_operators_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, type_operators_path());
    let module = krusty_ir(&runtime, type_operators_path());
    let out = temporary("krusty-type-operators-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_rewrites_containment_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_containment_path(),
        "PowerAssertContainment",
        "powerassert.PowerAssertContainmentKt",
        &["\nmyAssert(value in bag)\n", "\nmyAssert(value !in bag)\n"],
        str::to_string,
    );
}

/// `in` and `!in`, as expressions and as `when` conditions.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_containment_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, containment_path());
    let module = krusty_ir(&runtime, containment_path());
    let out = temporary("krusty-containment-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// `when` with and without a subject.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_when_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, whens_path());
    let module = krusty_ir(&runtime, whens_path());
    let out = temporary("krusty-whens-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// `const val`s at the top level and in objects, and the reads of them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_const_properties_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, constants_path());
    let expected = kotlinc_dump(&runtime, constants_path());
    let out = temporary("krusty-constants-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A parameter's default value is its own expression body, which reads the values before it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_parameter_defaults_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, defaults_path());
    let expected = kotlinc_dump(&runtime, defaults_path());
    let out = temporary("krusty-defaults-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A secondary constructor is its delegating call, the class's initializers when that call is the
/// superclass's, and its own statements.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_secondary_constructors_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, secondary_constructors_path());
    let expected = kotlinc_dump(&runtime, secondary_constructors_path());
    let out = temporary("krusty-secondary-constructors-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// An enum's entry is read by its class and name, however it is written.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_enum_entry_reads_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, enum_entries_path());
    let expected = kotlinc_dump(&runtime, enum_entries_path());
    let out = temporary("krusty-enum-entries-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// An `init` block is its class's member, among the properties it runs between.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_initializer_blocks_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, initializer_blocks_path());
    let expected = kotlinc_dump(&runtime, initializer_blocks_path());
    let out = temporary("krusty-initializer-blocks-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A `val` assigned in an `init` block or a constructor is a write to its backing field.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_backing_field_writes_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, field_writes_path());
    let expected = kotlinc_dump(&runtime, field_writes_path());
    let out = temporary("krusty-field-writes-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A Java type of unknown nullability or mutability is marked as flexible.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_platform_types_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, platform_types_path());
    let expected = kotlinc_dump(&runtime, platform_types_path());
    let out = temporary("krusty-platform-types-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A Java value committed to a type that rejects `null` is asserted not to be it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_platform_narrowing_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, platform_narrowing_path());
    let expected = kotlinc_dump(&runtime, platform_narrowing_path());
    let out = temporary("krusty-platform-narrowing-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// An annotation is the call of its class's constructor, with the arguments it wrote.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_annotated_declarations_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, annotations_path());
    let expected = kotlinc_dump(&runtime, annotations_path());
    let out = temporary("krusty-annotations-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// A dependency's constructor is named by its class and signature, and an argument the call leaves
/// to its default stays unwritten.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_dependency_constructor_calls_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, library_constructors_path());
    let expected = kotlinc_dump(&runtime, library_constructors_path());
    let out = temporary("krusty-library-constructors-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_refuses_a_construction_of_a_generic_dependency_class() {
    let (runtime, _) = runtime();
    let source = temporary("krusty-generic-constructor.kt");
    std::fs::write(&source, "fun entry(): Any = Pair(1, 2)\n").unwrap();
    let source = source.to_string_lossy().into_owned();
    let (module, diags) = krusty_ir_at(&runtime, &source, std::slice::from_ref(&source), &[]);
    assert_eq!(module, None);
    let messages: Vec<&str> = diags.diags.iter().map(|diag| diag.msg.as_str()).collect();
    assert_eq!(
        messages,
        ["compiler plugins cannot run on this code yet: krusty's plugin IR does not cover a construction of a generic dependency class"]
    );
}

/// A read and a write of the module's own property are the calls of its accessors, as kotlinc's IR
/// has them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_module_property_accesses_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, accesses_path());
    let expected = kotlinc_dump(&runtime, accesses_path());
    let out = temporary("krusty-accesses-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// The plugin IR's property is its initializer under the default accessors, so one with anything
/// else is refused.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_refuses_a_property_the_plugin_ir_does_not_carry() {
    let (runtime, _) = runtime();
    let source = temporary("krusty-written-accessor.kt");
    std::fs::write(&source, "val doubled: Int = 1\n    get() = field * 2\n").unwrap();
    let source = source.to_string_lossy().into_owned();
    let (module, diags) = krusty_ir_at(&runtime, &source, std::slice::from_ref(&source), &[]);
    assert_eq!(module, None);
    let messages: Vec<&str> = diags.diags.iter().map(|diag| diag.msg.as_str()).collect();
    assert_eq!(
        messages,
        ["compiler plugins cannot run on this code yet: krusty's plugin IR does not cover the written accessors of `doubled`"]
    );
}

/// A `setparam:` annotation belongs to the setter's parameter, which the plugin IR does not carry.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_refuses_a_setter_parameter_annotation() {
    let (runtime, _) = runtime();
    let cases = [
        "@setparam:Suppress(\"x\") var stored: Int = 1\n",
        "class Holder(@setparam:Suppress(\"x\") var stored: Int)\n",
        "class Holder {\n    @setparam:Suppress(\"x\") var stored: Int = 1\n}\n",
    ];
    for case in cases {
        let source = temporary("krusty-setparam.kt");
        std::fs::write(&source, case).unwrap();
        let source = source.to_string_lossy().into_owned();
        let (module, diags) = krusty_ir_at(&runtime, &source, std::slice::from_ref(&source), &[]);
        assert_eq!(module, None, "{case}");
        let messages: Vec<&str> = diags.diags.iter().map(|diag| diag.msg.as_str()).collect();
        assert_eq!(
            messages,
            ["compiler plugins cannot run on this code yet: krusty's plugin IR does not cover a `setparam:` annotation"],
            "{case}"
        );
    }
}

/// Visibilities, each kind of constant, an extension, a member and a generic call with an explicit
/// type argument, and offsets past characters that take two UTF-8 bytes.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_calls_and_constants_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, calls_path());
    let expected = kotlinc_dump(&runtime, calls_path());
    let out = temporary("krusty-calls-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

/// A read of a member property of a dependency is the call of its getter, as kotlinc's IR has it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_a_dependency_property_read_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, properties_path());
    let expected = kotlinc_dump(&runtime, properties_path());
    let out = temporary("krusty-properties-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

/// A write to a `var` member and to a top-level `var` of a dependency is the call of its setter,
/// and a read of a `val` member the call of its getter, in a module compiled beside its library.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_dependency_property_writes_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let library = temporary("writes-library");
    let _ = std::fs::remove_dir_all(&library);
    kotlinc(
        &runtime,
        &[stdlib(&runtime)],
        &library,
        &[Path::new(holder_path())],
        &[],
    );
    let libraries = [library];
    let module = krusty_ir_over(&runtime, writes_path(), &libraries);
    let expected = kotlinc_dump_over(&runtime, writes_path(), &libraries);
    let out = temporary("krusty-writes-dump.txt");
    let mut host = host_with_libraries(
        &runtime,
        &[dump_plugin(&runtime)],
        &[dump_option(&out)],
        &libraries,
    );
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

/// A file written with `\r\n` line breaks and one lone `\r`, which kotlinc reads as `\n`s: its
/// offsets, lines and columns are kotlinc's.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_measures_a_file_with_carriage_returns_as_kotlinc_reads_it() {
    let (runtime, _) = runtime();
    let text = std::fs::read_to_string(calls_path())
        .unwrap()
        .replace('\n', "\r\n")
        .replacen("\r\n", "\r", 3);
    assert!(text.contains("\r\n") && text.contains("\r\r"));
    let directory = temporary("carriage-returns");
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("CarriageReturns.kt");
    std::fs::write(&source, text).unwrap();
    let source = source.to_str().unwrap();
    let module = krusty_ir(&runtime, source);
    let expected = kotlinc_dump(&runtime, source);
    let out = temporary("krusty-carriage-returns-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn ir_the_host_cannot_build_is_refused_and_leaves_the_session_able_to_build_its_module() {
    let (runtime, _) = runtime();
    let out = temporary("refused-dump.txt");
    let _ = std::fs::remove_file(&out);
    let mut host = host_with_dump(&runtime, &out);
    // `twice` calls `add` with one argument too few.
    let mut wrong = sample();
    let StatementIr::Expression(statement) = &mut wrong.files[0].functions[0]
        .body
        .as_mut()
        .unwrap()
        .statements[1]
    else {
        unreachable!()
    };
    let ExpressionKind::Return(value) = &mut statement.kind else {
        unreachable!()
    };
    let ExpressionKind::Call(call) = &mut value.kind else {
        unreachable!()
    };
    call.arguments.pop();
    assert_eq!(
        host.generate(&wrong).unwrap_err(),
        HostError::Plugin {
            message: "a call to add passes 1 arguments to its 2 parameters".into()
        }
    );
    assert!(!out.exists());
    host.generate(&sample())
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(out.exists());
    assert_eq!(
        host.generate(&sample()).unwrap_err(),
        HostError::Plugin {
            message: "the session's module is already built; a session builds one module".into()
        }
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_module_is_built_only_in_an_open_session() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    assert_eq!(
        host.generate(&sample()).unwrap_err(),
        HostError::Plugin {
            message: "no session is open".into()
        }
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_module_whose_paths_do_not_name_every_source_is_refused() {
    let (runtime, _) = runtime();
    let (module, diags) = krusty_ir_at(&runtime, sample_path(), &[], &[]);
    assert_eq!(module, None);
    let diagnostics: Vec<(u32, u32, u32, &str)> = diags
        .diags
        .iter()
        .map(|diag| (diag.file, diag.span.lo, diag.span.hi, diag.msg.as_str()))
        .collect();
    assert_eq!(
        diagnostics,
        [(
            0,
            0,
            0,
            "compiler plugins need the path of every source: 0 paths were given for 1 sources"
        )]
    );
}

/// A function or parameter with something kotlinc's IR records that krusty's plugin IR does not
/// carry yet is refused where it is written, not built without it.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_function_with_what_the_plugin_ir_does_not_carry_is_refused_where_it_is_written() {
    let (runtime, _) = runtime();
    // Each source, the text the refusal spans and what it names.
    let cases = [
        (
            "suspend fun f() {}\n",
            "fun f() {}",
            "the `suspend` modifier of `f`",
        ),
        (
            "tailrec fun f(n: Int): Int { if (n > 0) return f(n - 1); return n }\n",
            "fun f(n: Int): Int { if (n > 0) return f(n - 1); return n }",
            "the `tailrec` modifier of `f`",
        ),
        (
            "fun f(vararg xs: Int) {}\n",
            "vararg xs: Int",
            "the `vararg` modifier of the parameter `xs` of `f`",
        ),
        (
            "fun f(n: @Suppress(\"x\") Int) {}\n",
            "@Suppress",
            "an annotated type in `f`",
        ),
        (
            "fun f(): @Suppress(\"x\") Int { return 1 }\n",
            "@Suppress",
            "an annotated type in `f`",
        ),
        (
            "fun f(xs: List<@Suppress(\"x\") Int>) {}\n",
            "@Suppress",
            "an annotated type in `f`",
        ),
        (
            "fun f() { val n: @Suppress(\"x\") Int = 1 }\n",
            "@Suppress",
            "an annotated type in `f`",
        ),
        (
            "fun f(): Any = emptyList<@Suppress(\"x\") Int>()\n",
            "@Suppress",
            "an annotated type in `f`",
        ),
    ];
    let directory = temporary("refused-shapes");
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join("Refused.kt");
    let source_path = source.to_str().unwrap().to_string();
    for (text, spanned, what) in cases {
        std::fs::write(&source, text).unwrap();
        let (module, diags) = krusty_ir_at(
            &runtime,
            &source_path,
            std::slice::from_ref(&source_path),
            &[],
        );
        assert_eq!(module, None, "{text}");
        let lo = text.find(spanned).unwrap() as u32;
        let diagnostics: Vec<(u32, u32, u32, &str)> = diags
            .diags
            .iter()
            .map(|diag| (diag.file, diag.span.lo, diag.span.hi, diag.msg.as_str()))
            .collect();
        let message = format!(
            "compiler plugins cannot run on this code yet: krusty's plugin IR does not cover {what}"
        );
        assert_eq!(
            diagnostics,
            [(0, lo, lo + spanned.len() as u32, message.as_str())],
            "{text}"
        );
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_host_rewrites_a_module_and_krusty_emits_and_runs_its_bytecode() {
    let (runtime, _) = runtime();
    let mut host = host_with(&runtime, &[rewrite_plugin(&runtime)], &[]);
    let source = "package rewrite_e2e\n\
                  fun add(x: Int): Int { return x }\n\
                  fun box(): String {\n\
                      val v = add(41)\n\
                      return \"x\".repeat(v)\n\
                  }\n";
    let stem = "RewriteRun";
    let path = temporary("rewrite-run/RewriteRun.kt");
    let path_str = path.to_string_lossy().into_owned();

    let mut diags = krusty::diag::DiagSink::new();
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem(stem)];
    let stems = [stem.to_string()];
    let paths = [path_str];
    let jdk = runtime.java_home.join("lib/modules");
    let stdlib_path = stdlib(&runtime);
    let classpath = arc_classpath(&stdlib_path, &jdk);
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath.clone()).expect("the JVM provider"),
    );
    let backend = krusty_jvm::JvmBackend::new(classpath);
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(platform),
        &krusty::features::Session::from(
            krusty::features::LangFeatures::from_source_in_environment(source),
        ),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);

    let mut classes = Vec::new();
    krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
        analysis,
        &stems,
        &paths,
        &backend,
        &mut host,
        &mut diags,
        &mut |_, (path, bytes)| {
            if let Some(internal) = path.strip_suffix(".class") {
                classes.push((internal.to_string(), bytes));
            }
        },
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    assert_eq!(
        crate::common::run_box(&classes, "rewrite_e2e.RewriteRunKt", &[stdlib_path]).as_deref(),
        Some("x".repeat(42).as_str())
    );
}

fn arc_classpath(stdlib: &Path, jdk: &Path) -> std::sync::Arc<krusty::jvm::classpath::Classpath> {
    std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(vec![
        stdlib.to_path_buf(),
        jdk.to_path_buf(),
    ]))
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_encodes_power_assert_ir_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, power_assert_source_path());
    let (module, diags) = krusty_ir_at(
        &runtime,
        power_assert_source_path(),
        &[power_assert_source_path().to_string()],
        &[],
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let module = module.expect("encoded PowerAssert module IR");
    let out = temporary("power-assert-host-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_matches_kotlinc_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_source_path(),
        "PowerAssert",
        "powerassert.PowerAssertKt",
        &["\nrequire(a == b)\n", "\nmyAssert(a == b)\n"],
        str::to_string,
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_classes_and_objects_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, class_and_object_source_path());
    let (module, diags) = krusty_ir_at(
        &runtime,
        class_and_object_source_path(),
        &[class_and_object_source_path().to_string()],
        &[],
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let module = module.expect("encoded ClassAndObject module IR");
    let out = temporary("class-object-host-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_rewrites_class_and_object_members_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_class_source_path(),
        "PowerAssertClass",
        "powerassert.PowerAssertClassKt",
        &[
            "\nmyAssert(helper(a) == b)\n",
            "\nrequire(this.helper(a) == b)\n",
        ],
        normalize_suite_identity,
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_rewrites_calls_of_inherited_members_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_supertypes_source_path(),
        "PowerAssertSupertypes",
        "powerassert.PowerAssertSupertypesKt",
        &[
            "\nmyAssert(person.greeting() == expected)\n",
            "\nmyAssert(loud.name() == expected)\n",
        ],
        str::to_string,
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_arithmetic_and_unary_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let expected = kotlinc_dump(&runtime, arithmetic_source_path());
    let (module, diags) = krusty_ir_at(
        &runtime,
        arithmetic_source_path(),
        &[arithmetic_source_path().to_string()],
        &[],
    );
    assert!(!diags.has_errors(), "{:#?}", diags.diags);
    let module = module.expect("encoded Arithmetic module IR");
    let out = temporary("arithmetic-host-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    host.generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn the_real_power_assert_plugin_rewrites_arithmetic_and_unary_on_jvm_and_wasm() {
    verify_real_power_assert_on_jvm_and_wasm(
        power_assert_arithmetic_source_path(),
        "PowerAssertArithmetic",
        "powerassert.PowerAssertArithmeticKt",
        &[
            "\nrequire(a + b == c)\n",
            "\nrequire(-x * 2 > y)\n",
            "\nmyAssert(b + s == n && c + n == expected)\n",
            "\nrequire(prefix + mask == \"ok\" && (mask and 3) shl 1 == 4)\n",
        ],
        str::to_string,
    );
}

fn normalize_suite_identity(output: &str) -> String {
    assert!(
        output.contains("Suite@"),
        "expected object identity toString output in PowerAssert diagram, got: {output:?}"
    );
    let mut normalized = String::with_capacity(output.len());
    let mut rest = output;
    while let Some(pos) = rest
        .find("powerassert.Suite@")
        .or_else(|| rest.find("Suite@"))
    {
        let prefix_len = if rest[pos..].starts_with("powerassert.Suite@") {
            "powerassert.Suite@".len()
        } else {
            "Suite@".len()
        };
        normalized.push_str(&rest[..pos]);
        normalized.push_str("<Suite>");
        let after = &rest[pos + prefix_len..];
        let hash_len = after
            .bytes()
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        rest = &after[hash_len..];
    }
    normalized.push_str(rest);
    normalized
}

fn verify_real_power_assert_on_jvm_and_wasm(
    source_path: &str,
    stem: &str,
    entry_fqn: &str,
    expected_snippets: &[&str],
    normalize: fn(&str) -> String,
) {
    let (runtime, env) = runtime();
    let power_assert_jar = PathBuf::from(power_assert_support::power_assert(&env));
    let options = vec![
        "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require".to_string(),
        "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.check".to_string(),
        "plugin:org.jetbrains.kotlin.powerassert:function=powerassert.myAssert".to_string(),
    ];

    let kotlinc_classes_dir = temporary(&format!("power-assert-kotlinc-{stem}"));
    let _ = std::fs::remove_dir_all(&kotlinc_classes_dir);
    std::fs::create_dir_all(&kotlinc_classes_dir).unwrap();
    let plugin_flag = format!("-Xplugin={}", power_assert_jar.display());
    let mut args = vec![OsStr::new(&plugin_flag)];
    for opt in &options {
        args.push(OsStr::new("-P"));
        args.push(OsStr::new(opt));
    }
    kotlinc(
        &runtime,
        &[stdlib(&runtime)],
        &kotlinc_classes_dir,
        &[Path::new(source_path)],
        &args,
    );
    let kotlinc_classes = collect_class_bytes(&kotlinc_classes_dir);
    let expected = crate::common::run_box(&kotlinc_classes, entry_fqn, &[stdlib(&runtime)])
        .expect("kotlinc PowerAssert box() result");
    for snippet in expected_snippets {
        assert!(
            expected.contains(snippet),
            "expected transformed power-assert diagram containing {snippet:?}, got: {expected:?}"
        );
    }

    let source_text = std::fs::read_to_string(source_path).unwrap();
    let stems = vec![stem.to_string()];
    let paths = vec![source_path.to_string()];

    // Run real power-assert plugin via host on JVM backend.
    let jvm_stdlib = stdlib(&runtime);
    let jdk = runtime.java_home.join("lib/modules");
    let jvm_classpath = arc_classpath(&jvm_stdlib, &jdk);
    let jvm_platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(jvm_classpath.clone())
            .expect("the JVM provider"),
    );
    let mut jvm_host = host_with(&runtime, std::slice::from_ref(&power_assert_jar), &options);
    let mut jvm_diags = krusty::diag::DiagSink::new();
    let jvm_analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &[krusty::source::SourceInput::kotlin(&source_text).with_file_stem(stem)],
        krusty::frontend::PlatformProvider::jvm(jvm_platform),
        &krusty::features::Session::from(
            krusty::features::LangFeatures::from_source_in_environment(&source_text),
        ),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut jvm_diags,
    );
    assert!(!jvm_diags.has_errors(), "{:#?}", jvm_diags.diags);
    let jvm_backend = krusty_jvm::JvmBackend::new(jvm_classpath);
    let mut jvm_classes = Vec::new();
    krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
        jvm_analysis,
        &stems,
        &paths,
        &jvm_backend,
        &mut jvm_host,
        &mut jvm_diags,
        &mut |_, (path, bytes)| {
            if let Some(internal) = path.strip_suffix(".class") {
                jvm_classes.push((internal.to_string(), bytes));
            }
        },
    );
    assert!(!jvm_diags.has_errors(), "{:#?}", jvm_diags.diags);
    let jvm_actual = crate::common::run_box(&jvm_classes, entry_fqn, &[jvm_stdlib])
        .expect("krusty JVM PowerAssert box() result");
    assert_eq!(normalize(&jvm_actual), normalize(&expected));

    // Run real power-assert plugin via host on Wasm backend.
    let wasm_stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::WasmJs,
    )
    .expect("WasmJs stdlib KLIB");
    let wasm_libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            wasm_stdlib,
            krusty::klib_libraries::KlibStdlibSemantics::Wasm,
        ),
    ])
    .expect("open WasmJs stdlib KLIB");
    let mut wasm_host = host_with(&runtime, std::slice::from_ref(&power_assert_jar), &options);
    let mut wasm_diags = krusty::diag::DiagSink::new();
    let wasm_analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(&source_text).with_file_stem(stem)],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::WasmJs,
            Box::new(wasm_libraries.for_compilation()),
        ),
        &krusty::features::Session::from(
            krusty::features::LangFeatures::from_source_in_environment(&source_text),
        ),
        &mut wasm_diags,
    );
    assert!(!wasm_diags.has_errors(), "{:#?}", wasm_diags.diags);
    let wasm_backend = krusty_wasm::WasmBackend::new(krusty_wasm::WasmTarget::Js)
        .with_entry(krusty::backend::Entry::Box);
    let mut wasm_artifacts = Vec::new();
    krusty::plugin_ir_apply::emit_analyzed_with_module_ir_plugin(
        wasm_analysis,
        &stems,
        &paths,
        &wasm_backend,
        &mut wasm_host,
        &mut wasm_diags,
        &mut |_, artifact| wasm_artifacts.push(artifact),
    );
    assert!(!wasm_diags.has_errors(), "{:#?}", wasm_diags.diags);
    let wasm_dir = temporary(&format!("power-assert-wasm-run-{stem}"));
    let _ = std::fs::remove_dir_all(&wasm_dir);
    std::fs::create_dir_all(&wasm_dir).unwrap();
    let mut loader = None;
    for (name, bytes) in &wasm_artifacts {
        std::fs::write(wasm_dir.join(name), bytes).unwrap();
        if name.ends_with(".mjs") {
            loader = Some(wasm_dir.join(name));
        }
    }
    let output = std::process::Command::new("node")
        .arg("--no-warnings")
        .arg(loader.expect("emitted wasm loader .mjs"))
        .output()
        .expect("run node on PowerAssert Wasm module");
    assert!(
        output.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let wasm_actual = stdout
        .split_once(krusty::backend::BOX_RESULT_FRAME)
        .map(|(_, value)| value.strip_suffix('\n').unwrap_or(value))
        .unwrap_or_else(|| panic!("missing BOX_RESULT_FRAME in wasm output: {stdout:?}"));
    assert_eq!(normalize(wasm_actual), normalize(&expected));
}

fn collect_class_bytes(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("class") {
                let rel = path.strip_prefix(base).unwrap();
                let internal = rel
                    .with_extension("")
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                out.push((internal, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

/// A value no one takes is coerced to `Unit`, inside the braces of a branch or a `finally`.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_discarded_results_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, discarded_results_path());
    let expected = kotlinc_dump(&runtime, discarded_results_path());
    let out = temporary("krusty-discarded-results-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Loops and the jumps out of them.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_loops_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, loops_path());
    let expected = kotlinc_dump(&runtime, loops_path());
    let out = temporary("krusty-loops-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Increments and augmented assignments keep the origin of the operator written.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_updates_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, updates_path());
    let expected = kotlinc_dump(&runtime, updates_path());
    let out = temporary("krusty-updates-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}

/// Updating a property calls its accessors with the operator's origin, saving what kotlinc saves.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_builds_the_ir_of_property_updates_as_kotlinc_does() {
    let (runtime, _) = runtime();
    let module = krusty_ir(&runtime, property_updates_path());
    let expected = kotlinc_dump(&runtime, property_updates_path());
    let out = temporary("krusty-property-updates-dump.txt");
    let mut host = host_with_dump(&runtime, &out);
    let returned = host
        .generate(&module)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), expected);
    assert_eq!(returned, module);
}
