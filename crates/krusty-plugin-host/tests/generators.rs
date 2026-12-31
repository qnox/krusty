//! The plugins' FIR declaration generators, run by the real host.

#[path = "support/compilation.rs"]
mod compilation;
#[path = "support/metro.rs"]
mod metro;
mod support;

use compilation::{session, stdlib};
use krusty_plugin_api::ir::{
    self, BodyIr, ClassIr, ClassName, Classifier, Constant, ConstructorIr, ExpressionIr,
    ExpressionKind, FileIr, FunctionIr, ModuleIr, ParameterIr, Span, StatementIr, TypeArgument,
    TypeIdentity, TypeParameterOwner,
};
use krusty_plugin_host::{
    provision_artifact, AnnotationHeader, AnnotationValue, ArtifactPin, ClassHeader, ClassKind,
    Curl, GeneratedCallable, GeneratedClass, GeneratedDeclarations, GeneratedMember,
    GeneratedTopLevel, Host, HostError, MemberHeader, MemberKind, Modality, Modifiers,
    ModuleHeaders, ParameterHeader, TypeParameterHeader, Variance, Visibility,
};
use metro::{metro, METRO, METRO_JAVA};
use support::{kotlinc, runtime, runtime_running_java, start};

fn name(package: &str, classes: &[&str]) -> ClassName {
    ClassName {
        package: package.into(),
        classes: classes.iter().map(|class| class.to_string()).collect(),
    }
}

fn class_type(class: ClassName, arguments: Vec<TypeArgument>, nullable: bool) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class { class, arguments },
        nullable,
        annotations: vec![],
    }
}

fn kotlin(class: &str) -> TypeIdentity {
    class_type(name("kotlin", &[class]), Vec::new(), false)
}

fn sent(simple: &str, kind: ClassKind, annotations: Vec<ClassName>) -> ClassHeader {
    ClassHeader {
        name: name("demo", &[simple]),
        local_name: None,
        kind,
        visibility: Visibility::Public,
        modality: None,
        modifiers: Modifiers::default(),
        annotations: annotations
            .into_iter()
            .map(AnnotationHeader::bare)
            .collect(),
        type_parameters: vec![],
        captured_type_parameters: vec![],
        supertypes: vec![kotlin("Any")],
        members: vec![],
    }
}

fn callable(kind: MemberKind, simple: &str, ty: TypeIdentity) -> MemberHeader {
    MemberHeader {
        kind,
        name: simple.into(),
        visibility: Visibility::Public,
        modality: Some(Modality::Final),
        is_override: false,
        modifiers: Modifiers::default(),
        annotations: vec![],
        type_parameters: vec![],
        context_parameters: vec![],
        receiver: None,
        parameters: vec![],
        ty: Some(ty),
    }
}

/// The fixture's one declaration key, as the host names it.
const KEY: &str = "fixture.Key#0";

fn generated(header: MemberHeader) -> GeneratedCallable {
    GeneratedCallable {
        header,
        generated_by: KEY.into(),
    }
}

/// An annotation with an argument of every kind.
fn every_argument() -> AnnotationHeader {
    use AnnotationValue as V;
    let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    let values = [
        ("boolean", V::Boolean(true)),
        ("byte", V::Byte(-2)),
        ("short", V::Short(-300)),
        ("int", V::Int(-70_000)),
        ("long", V::Long(-5_000_000_000)),
        ("ubyte", V::UByte(200)),
        ("ushort", V::UShort(60_000)),
        ("uint", V::UInt(4_000_000_000)),
        ("ulong", V::ULong(u64::MAX)),
        ("float", V::Float(f32::NAN.to_bits() | 1)),
        ("double", V::Double((-0.0f64).to_bits())),
        ("char", V::Char(0xD800)),
        (
            "string",
            V::String([units("a"), vec![0xD800], units("é")].concat()),
        ),
        (
            "entry",
            V::Enum {
                class: name("kotlin", &["DeprecationLevel"]),
                entry: "HIDDEN".into(),
            },
        ),
        (
            "literal",
            V::Class {
                class: name("kotlin", &["String"]),
                array_dimensions: 2,
            },
        ),
        (
            "nested",
            V::Annotation(AnnotationHeader {
                class: name("kotlin", &["ReplaceWith"]),
                arguments: vec![("expression".into(), V::String(units("x")))],
            }),
        ),
        ("array", V::Array(vec![V::Int(1), V::Int(2)])),
        ("empty", V::Array(vec![])),
    ];
    AnnotationHeader {
        class: name("demo", &["Every"]),
        arguments: values
            .into_iter()
            .map(|(parameter, value)| (parameter.to_string(), value))
            .collect(),
    }
}

/// The generator fixture's classes, compiled by the runtime's own compiler into `directory`.
fn generator_plugin(directory: &std::path::Path) -> String {
    let (runtime, _) = runtime();
    let classes = directory.join("classes");
    let services = classes.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.GeneratorRegistrar\n",
    )
    .unwrap();
    kotlinc(
        &runtime,
        &runtime.compiler_classpath,
        &classes,
        &[concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/generator/Generator.kt"
        )
        .as_ref()],
        &[],
    );
    classes.to_string_lossy().into_owned()
}

/// A host with the generator fixture loaded and a session over the standard library open.
fn hosted_generator(test: &str) -> Host {
    let (runtime, env) = runtime();
    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "plugin-host-generator-{test}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    let plugin = generator_plugin(&directory);
    let mut host = start(&runtime, &env);
    host.load(&[plugin], &[]).unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    host
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn generators_add_classes_members_and_top_level_callables() {
    let mut host = hosted_generator("adds");
    let module = ModuleHeaders {
        classes: vec![
            sent("Marker", ClassKind::Annotation, vec![]),
            sent("Thing", ClassKind::Class, vec![]),
            sent("Plain", ClassKind::Class, vec![]),
        ],
        callables: vec![],
    };

    let mut module = module;
    module.classes[1].annotations = vec![
        AnnotationHeader::bare(name("demo", &["Marker"])),
        every_argument(),
    ];

    let declarations = host.fir_generate(&module).unwrap();

    let type_parameter = TypeIdentity {
        classifier: Classifier::TypeParameter {
            owner: TypeParameterOwner::Class(name("demo", &["Registry"])),
            index: 0,
            definitely_non_null: false,
        },
        nullable: false,
        annotations: vec![],
    };
    let registry = GeneratedClass {
        name: name("demo", &["Registry"]),
        kind: ClassKind::Interface,
        visibility: Visibility::Public,
        modality: Some(Modality::Abstract),
        modifiers: Modifiers::default(),
        annotations: vec![],
        type_parameters: vec![TypeParameterHeader {
            name: "T".into(),
            variance: Variance::Invariant,
            reified: false,
            bounds: vec![class_type(name("kotlin", &["Any"]), Vec::new(), true)],
        }],
        captured_type_parameters: vec![],
        supertypes: vec![class_type(
            name("kotlin", &["Comparable"]),
            vec![TypeArgument::Invariant(type_parameter)],
            false,
        )],
        members: vec![],
        generated_by: KEY.into(),
    };
    let companion = GeneratedClass {
        name: name("demo", &["Thing", "Companion"]),
        kind: ClassKind::Object,
        visibility: Visibility::Public,
        modality: Some(Modality::Final),
        modifiers: Modifiers {
            companion: true,
            ..Modifiers::default()
        },
        annotations: vec![],
        type_parameters: vec![],
        captured_type_parameters: vec![],
        supertypes: vec![kotlin("Any")],
        members: vec![generated(MemberHeader {
            visibility: Visibility::Private,
            ..callable(
                MemberKind::PrimaryConstructor,
                "<init>",
                class_type(name("demo", &["Thing", "Companion"]), Vec::new(), false),
            )
        })],
        generated_by: KEY.into(),
    };
    assert_eq!(
        declarations,
        GeneratedDeclarations {
            classes: vec![registry, companion],
            members: vec![GeneratedMember {
                owner: name("demo", &["Thing"]),
                callable: generated(MemberHeader {
                    annotations: module.classes[1].annotations.clone(),
                    parameters: vec![ParameterHeader {
                        name: "prefix".into(),
                        ty: kotlin("String"),
                        vararg: false,
                        has_default: false,
                        annotations: vec![],
                    }],
                    ..callable(MemberKind::Function, "describe", kotlin("String"))
                }),
            }],
            callables: vec![GeneratedTopLevel {
                package: "demo".into(),
                callable: generated(callable(MemberKind::Function, "markedCount", kotlin("Int"))),
            }],
        }
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn an_ir_extension_finds_a_generated_function_by_its_declaration_key() {
    let mut host = hosted_generator("bodies");
    let mut thing = sent("Thing", ClassKind::Class, vec![]);
    thing.annotations = vec![AnnotationHeader::bare(name("demo", &["Marker"]))];
    let declarations = host
        .fir_generate(&ModuleHeaders {
            classes: vec![sent("Marker", ClassKind::Annotation, vec![]), thing],
            callables: vec![],
        })
        .unwrap();
    let [describe] = &declarations.members[..] else {
        panic!("one generated member: {declarations:?}");
    };

    let span = Span { start: 14, end: 25 };
    let function = FunctionIr {
        span: Span::SYNTHETIC,
        name: "describe".into(),
        visibility: ir::Visibility::Public,
        modality: ir::Modality::Final,
        is_operator: false,
        is_infix: false,
        generated_by: Some(describe.callable.generated_by.clone()),
        parameters: vec![ParameterIr {
            span: Span::SYNTHETIC,
            name: "prefix".into(),
            ty: kotlin("String"),
            annotations: vec![],
            default: None,
        }],
        return_type: kotlin("String"),
        annotations: vec![],
        body: None,
    };
    let module = ModuleIr {
        files: vec![FileIr {
            path: "/demo/Thing.kt".into(),
            package: "demo".into(),
            text: "package demo\n\nclass Thing\n".into(),
            functions: vec![],
            properties: vec![],
            classes: vec![ClassIr {
                span,
                name: "Thing".into(),
                outer: None,
                companion: false,
                kind: ir::ClassKind::Class,
                visibility: ir::Visibility::Public,
                modality: ir::Modality::Final,
                super_types: vec![kotlin("Any")],
                annotations: vec![],
                constructor: Some(ConstructorIr {
                    span,
                    visibility: ir::Visibility::Public,
                    parameters: vec![],
                    annotations: vec![],
                }),
                secondary_constructors: Vec::new(),
                initializers: Vec::new(),
                functions: vec![function.clone()],
                properties: vec![],
            }],
        }],
    };

    let mut expected = module.clone();
    expected.files[0].classes[0].functions[0].body = Some(BodyIr {
        span: Span::SYNTHETIC,
        statements: vec![StatementIr::Expression(ExpressionIr {
            span: Span::SYNTHETIC,
            kind: ExpressionKind::Return(Box::new(ExpressionIr {
                span: Span::SYNTHETIC,
                kind: ExpressionKind::Constant(Constant::String("described".into())),
            })),
        })],
    });
    assert_eq!(host.generate(&module).unwrap(), expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_generated_parameter_modifier_krusty_cannot_take_is_refused_by_name() {
    let mut host = hosted_generator("refuses");
    let module = ModuleHeaders {
        classes: vec![
            sent("Inlining", ClassKind::Annotation, vec![]),
            sent(
                "Runner",
                ClassKind::Class,
                vec![name("demo", &["Inlining"])],
            ),
        ],
        callables: vec![],
    };

    assert_eq!(
        host.fir_generate(&module).unwrap_err(),
        HostError::Plugin {
            message: "the plugin generated the `noinline` parameter block, which krusty does not take yet"
                .into()
        }
    );
}

/// The runtime library the sources of a Metro module compile against.
const METRO_RUNTIME: (&str, u64) = (
    "9ab8bf5adc89936ef8e7061231cfa2b03b796b22cf6e2eb0bf2cc7486c42fbcd",
    155_776,
);

pub fn metro_runtime() -> std::path::PathBuf {
    let (_, env) = runtime_running_java(METRO_JAVA);
    let pin = ArtifactPin {
        group: "dev.zacsweers.metro".into(),
        artifact: "runtime-jvm".into(),
        version: METRO.0.into(),
        sha256: METRO_RUNTIME.0.into(),
        size: METRO_RUNTIME.1,
    };
    provision_artifact(
        &pin,
        "the plugin host test",
        &env,
        &Curl,
        &mut std::io::stderr(),
    )
    .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and Metro"]
fn metro_generates_a_factory_for_an_injected_class_and_a_graph_implementation() {
    let (runtime, env) = runtime_running_java(METRO_JAVA);
    let mut host = start(&runtime, &env);
    host.load(&[metro()], &[]).unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime), metro_runtime()]))
        .unwrap();
    let metro_annotation = |simple: &str| name("dev.zacsweers.metro", &[simple]);
    let module = ModuleHeaders {
        classes: vec![
            sent("Thing", ClassKind::Class, vec![metro_annotation("Inject")]),
            sent(
                "AppGraph",
                ClassKind::Interface,
                vec![metro_annotation("DependencyGraph")],
            ),
        ],
        callables: vec![],
    };

    let declarations = host.fir_generate(&module).unwrap();

    let classes: Vec<_> = declarations
        .classes
        .iter()
        .map(|class| {
            // The number after `#` says which instance, which the order of requests decides.
            let (key, _) = class.generated_by.rsplit_once('#').expect("a key token");
            let key = key
                .strip_prefix("dev.zacsweers.metro.compiler.fir.Keys$")
                .unwrap_or(key);
            (
                class.name.clone(),
                class.kind,
                class.modifiers.companion,
                key,
            )
        })
        .collect();
    assert_eq!(
        classes,
        [
            (
                name("demo", &["Thing", "MetroFactory"]),
                ClassKind::Object,
                false,
                "InjectConstructorFactoryClassDeclaration"
            ),
            (
                name("demo", &["AppGraph", "Companion"]),
                ClassKind::Object,
                true,
                "MetroGraphCreatorsObjectDeclaration"
            ),
            (
                name("demo", &["AppGraph", "Impl"]),
                ClassKind::Class,
                false,
                "GraphImplClassDeclaration"
            ),
        ]
    );
    assert_eq!(declarations.classes[0].annotations, [hidden_from_sources()]);
    assert_eq!(declarations.members, []);
    assert_eq!(declarations.callables, []);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and Metro"]
fn metro_gives_a_graphs_own_companion_its_creator() {
    let (runtime, env) = runtime_running_java(METRO_JAVA);
    let mut host = start(&runtime, &env);
    host.load(&[metro()], &[]).unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime), metro_runtime()]))
        .unwrap();
    let graph = vec![name("dev.zacsweers.metro", &["DependencyGraph"])];
    let mut companion = sent("Companion", ClassKind::Object, vec![]);
    companion.name = name("demo", &["AppGraph", "Companion"]);
    companion.modifiers.companion = true;
    // The constructor a source object has, as krusty sends it.
    companion.members = vec![MemberHeader {
        visibility: Visibility::Private,
        ..callable(
            MemberKind::PrimaryConstructor,
            "<init>",
            class_type(name("demo", &["AppGraph", "Companion"]), Vec::new(), false),
        )
    }];
    let module = ModuleHeaders {
        classes: vec![sent("AppGraph", ClassKind::Interface, graph), companion],
        callables: vec![],
    };

    let declarations = host.fir_generate(&module).unwrap();

    let classes: Vec<_> = declarations
        .classes
        .iter()
        .map(|class| class.name.clone())
        .collect();
    assert_eq!(classes, [name("demo", &["AppGraph", "Impl"])]);
    let functions: Vec<_> = declarations
        .members
        .iter()
        .filter(|member| member.callable.header.kind == MemberKind::Function)
        .map(|member| (member.owner.clone(), member.callable.header.name.clone()))
        .collect();
    assert_eq!(
        functions,
        [(
            name("demo", &["AppGraph", "Companion"]),
            "invoke".to_string()
        )]
    );
}

/// The annotation Metro hides its synthesized declarations with.
fn hidden_from_sources() -> AnnotationHeader {
    let message = "This synthesized declaration should not be used directly";
    AnnotationHeader {
        class: name("kotlin", &["Deprecated"]),
        arguments: vec![
            (
                "message".into(),
                AnnotationValue::String(message.encode_utf16().collect()),
            ),
            (
                "level".into(),
                AnnotationValue::Enum {
                    class: name("kotlin", &["DeprecationLevel"]),
                    entry: "HIDDEN".into(),
                },
            ),
        ],
    }
}
