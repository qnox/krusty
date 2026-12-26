//! The plugins' FIR declaration generators, run by the real host.

#[path = "support/compilation.rs"]
mod compilation;
mod support;

use compilation::{session, stdlib};
use krusty_plugin_api::ir::{
    ClassName, Classifier, TypeArgument, TypeIdentity, TypeParameterOwner,
};
use krusty_plugin_host::{
    ClassHeader, ClassKind, GeneratedCallable, GeneratedClass, GeneratedDeclarations,
    GeneratedMember, GeneratedTopLevel, Host, HostError, MemberHeader, MemberKind, Modality,
    Modifiers, ModuleHeaders, ParameterHeader, TypeParameterHeader, Variance, Visibility,
};
use support::{kotlinc, runtime, start};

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
        annotations,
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
        annotations: vec![],
        type_parameters: vec![],
        context_parameters: vec![],
        receiver: None,
        parameters: vec![],
        ty: Some(ty),
    }
}

const KEY: &str = "fixture.Key";

fn generated(header: MemberHeader) -> GeneratedCallable {
    GeneratedCallable {
        header,
        modifiers: Modifiers::default(),
        generated_by: KEY.into(),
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
            sent("Thing", ClassKind::Class, vec![name("demo", &["Marker"])]),
            sent("Plain", ClassKind::Class, vec![]),
        ],
        callables: vec![],
    };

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
