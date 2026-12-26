//! The real host: kotlin-compiler-embeddable from Maven Central in a JVM, loading the real
//! power-assert plugin jar. Ignored by default because it downloads; CI runs it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use krusty_plugin_api::ir::{
    ClassName, Classifier, TypeArgument, TypeIdentity, TypeParameterOwner,
};
use krusty_plugin_host::{
    provision_artifact, AnnotationHeader, ArtifactPin, ClassHeader, ClassKind, ClassStatus, Curl,
    Environment, Host, HostError, HostRuntime, LoadedPlugin, MemberHeader, MemberKind,
    MemberStatus, Modality, Modifiers, ModuleHeaders, ParameterHeader, TopLevelHeader,
    TypeParameterHeader, Variance, Visibility,
};
use sha2::{Digest, Sha256};

#[path = "support/compilation.rs"]
mod compilation;
#[path = "support/metro.rs"]
mod metro;
#[path = "support/power_assert.rs"]
mod power_assert_support;
mod support;
use compilation::{session, stdlib};
use metro::{metro, METRO_JAVA};
use support::{kotlinc, runtime, runtime_running_java, start};

fn pinned_plugin(artifact: &str, pins: &[(&str, &str, u64)]) -> ArtifactPin {
    let release = support::kotlin_version();
    let &(version, sha256, size) = pins
        .iter()
        .find(|(version, _, _)| *version == release)
        .unwrap_or_else(|| panic!("no {artifact} jar is pinned for Kotlin {release}"));
    ArtifactPin {
        group: "org.jetbrains.kotlin".into(),
        artifact: artifact.into(),
        version: version.into(),
        sha256: sha256.into(),
        size,
    }
}

/// The power-assert jar, provisioned like any pinned jar and at most once per test process.
fn power_assert() -> String {
    let (_, env) = runtime();
    power_assert_support::power_assert(&env)
}

fn digest(path: &Path) -> String {
    std::fs::read(path)
        .map(|bytes| {
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .unwrap_or_default()
}

/// A cache of its own under the test target directory, removed when dropped.
struct ScratchCache(PathBuf);

impl ScratchCache {
    fn new(name: &str) -> Self {
        ScratchCache(
            PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("plugin-host-{name}-{}", std::process::id())),
        )
    }
}

impl Drop for ScratchCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn started(runtime: &HostRuntime, env: &Environment) -> (Result<(), HostError>, String) {
    let mut report = Vec::new();
    let result = Host::start(runtime, env, &mut report).map(drop);
    (result, String::from_utf8(report).unwrap())
}

fn compiling() -> String {
    format!(
        "info: compiling krusty's plugin host for kotlinc {}, once; later builds reuse it\n",
        support::kotlin_version()
    )
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn power_assert_loads_with_its_options_and_registers_its_extensions() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    let plugins = host
        .load(
            &[power_assert()],
            &["plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require".into()],
        )
        .unwrap();
    assert_eq!(
        plugins,
        [LoadedPlugin {
            registrar: "org.jetbrains.kotlin.powerassert.PowerAssertCompilerPluginRegistrar".into(),
            plugin_id: "org.jetbrains.kotlin.powerassert".into(),
            supports_k2: true,
            extensions: vec![
                ("org.jetbrains.kotlin.irGenerationExtension".into(), 1),
                (
                    "org.jetbrains.kotlin.fir.extensions.firExtensionRegistrar".into(),
                    1
                ),
            ],
            fir_extensions: vec![(
                "org.jetbrains.kotlin.fir.analysis.extensions.FirAdditionalCheckersExtension"
                    .into(),
                1
            )],
        }]
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn an_option_the_plugin_does_not_declare_fails_with_kotlincs_message() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    let error = host
        .load(
            &[power_assert()],
            &["plugin:org.jetbrains.kotlin.powerassert:nope=x".into()],
        )
        .unwrap_err();
    assert_eq!(
        error,
        HostError::Plugin {
            message: "Unsupported plugin option: org.jetbrains.kotlin.powerassert:nope=x".into()
        }
    );
    // The host survives a refused request.
    assert_eq!(host.load(&[], &[]).unwrap(), []);
}

/// The JVM's own logging writes to stdout unless told otherwise, and `JDK_JAVA_OPTIONS` can turn
/// more of it on there; the host's protocol is not interrupted by it.
#[cfg(unix)]
#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn jvm_logging_on_stdout_does_not_reach_the_protocol() {
    let (mut runtime, env) = runtime();
    let scratch = ScratchCache::new("jvm-logging");
    std::fs::create_dir_all(&scratch.0).unwrap();
    let java = scratch.0.join("java");
    std::fs::write(
        &java,
        format!(
            "#!/bin/sh\nJDK_JAVA_OPTIONS='-Xlog:gc*:stdout' exec '{}' \"$@\"\n",
            runtime.java.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&java).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    std::fs::set_permissions(&java, permissions).unwrap();
    runtime.java = java;
    let mut host = start(&runtime, &env);
    assert_eq!(host.load(&[], &[]).unwrap(), []);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_classpath_entry_that_declares_no_registrar_loads_no_plugin() {
    let (runtime, env) = runtime();
    let stdlib = runtime
        .compiler_classpath
        .iter()
        .find(|jar| jar.ends_with(format!("kotlin-stdlib-{}.jar", support::kotlin_version())))
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mut host = start(&runtime, &env);
    assert_eq!(host.load(&[stdlib], &[]).unwrap(), []);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_plugin_classpath_entry_that_does_not_exist_is_refused() {
    let (runtime, env) = runtime();
    let missing = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("plugin-host-missing.jar")
        .to_string_lossy()
        .into_owned();
    let mut host = start(&runtime, &env);
    assert_eq!(
        host.load(std::slice::from_ref(&missing), &[]).unwrap_err(),
        HostError::Plugin {
            message: format!("plugin classpath entry {missing} does not exist")
        }
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_plugin_classpath_entry_that_is_not_a_jar_is_refused() {
    let (runtime, env) = runtime();
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-host-not-a-jar-{}.jar", std::process::id()));
    std::fs::write(&path, "not a jar").unwrap();
    let entry = path.to_string_lossy().into_owned();
    let mut host = start(&runtime, &env);
    assert_eq!(
        host.load(std::slice::from_ref(&entry), &[]).unwrap_err(),
        HostError::Plugin {
            message: format!(
                "plugin classpath entry {entry} is not a jar: zip END header not found"
            )
        }
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_plugin_declaring_a_legacy_component_registrar_is_refused() {
    use std::io::Write;
    let (runtime, env) = runtime();
    let jar = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-host-legacy-{}.jar", std::process::id()));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file(
        "META-INF/services/org.jetbrains.kotlin.compiler.plugin.ComponentRegistrar",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"# the K1 entry point\nexample.LegacyRegistrar\n")
        .unwrap();
    zip.finish().unwrap();
    let mut host = start(&runtime, &env);
    assert_eq!(
        host.load(&[jar.to_string_lossy().into_owned()], &[])
            .unwrap_err(),
        HostError::Plugin {
            message: "the plugin classpath declares the legacy ComponentRegistrar \
                      example.LegacyRegistrar; the plugin host loads CompilerPluginRegistrar \
                      plugins only"
                .into()
        }
    );
    assert_eq!(host.load(&[], &[]).unwrap(), []);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn the_adapter_is_compiled_once_and_then_reused_silently() {
    let (runtime, mut env) = runtime();
    let cache = ScratchCache::new("adapter");
    env.cache_dir = cache.0.clone();
    assert_eq!(started(&runtime, &env), (Ok(()), compiling()));
    assert_eq!(started(&runtime, &env), (Ok(()), String::new()));
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn an_adapter_built_against_other_pins_for_the_same_kotlin_version_is_not_reused() {
    let (runtime, mut env) = runtime();
    let cache = ScratchCache::new("repinned");
    env.cache_dir = cache.0.clone();
    assert_eq!(started(&runtime, &env), (Ok(()), compiling()));
    // The same Kotlin version and jars, but a corrected pin: what was built against the old
    // identity does not stand for the new one.
    let mut repinned = runtime.clone();
    repinned.compiler_identity = "0".repeat(64);
    assert_eq!(started(&repinned, &env), (Ok(()), compiling()));
    assert_eq!(started(&repinned, &env), (Ok(()), String::new()));
    let builds = std::fs::read_dir(cache.0.join("adapter")).unwrap().count();
    assert_eq!(builds, 2);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn an_altered_adapter_jar_is_rebuilt_rather_than_run() {
    let (runtime, mut env) = runtime();
    let cache = ScratchCache::new("altered");
    env.cache_dir = cache.0.clone();
    assert_eq!(started(&runtime, &env), (Ok(()), compiling()));
    let build = std::fs::read_dir(cache.0.join("adapter"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(
        build.join("krusty-plugin-host.jar"),
        b"not the jar that was built",
    )
    .unwrap();
    assert_eq!(started(&runtime, &env), (Ok(()), compiling()));
    assert_eq!(started(&runtime, &env), (Ok(()), String::new()));
}

#[test]
#[ignore = "downloads power-assert"]
fn parallel_tests_share_one_fetch_of_the_plugin_jar() {
    let jars: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(power_assert)).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });
    assert!(jars.iter().all(|jar| *jar == jars[0]), "{jars:?}");
    assert_eq!(
        digest(Path::new(&jars[0])),
        power_assert_support::power_assert_pin().sha256
    );
    let leftovers: Vec<_> = std::fs::read_dir(Path::new(&jars[0]).parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().contains(".partial-"))
        .collect();
    assert_eq!(leftovers, Vec::<std::ffi::OsString>::new());
}

/// The lifecycle fixture's classes (`tests/fixtures/Registrars.kt`), compiled once per test process
/// by the runtime's own compiler.
fn fixture_classes() -> PathBuf {
    static CLASSES: OnceLock<PathBuf> = OnceLock::new();
    CLASSES
        .get_or_init(|| {
            let (runtime, _) = runtime();
            let classes = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("plugin-host-fixture-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&classes);
            kotlinc(
                &runtime,
                &runtime.compiler_classpath,
                &classes,
                &[concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/Registrars.kt").as_ref()],
                &[],
            );
            classes
        })
        .clone()
}

/// A plugin jar of the fixture classes that declares `registrars`, in order, and the fixture's
/// option processor.
fn fixture_jar(name: &str, registrars: &[&str]) -> String {
    use std::io::Write;
    let classes = fixture_classes();
    let jar = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-host-{name}-{}.jar", std::process::id()));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for class in std::fs::read_dir(classes.join("fixture")).unwrap() {
        let class = class.unwrap();
        zip.start_file(
            format!("fixture/{}", class.file_name().to_string_lossy()),
            options,
        )
        .unwrap();
        zip.write_all(&std::fs::read(class.path()).unwrap())
            .unwrap();
    }
    let services = [
        (
            "org.jetbrains.kotlin.compiler.plugin.CommandLineProcessor",
            "fixture.Options\n".to_string(),
        ),
        (
            "org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar",
            registrars
                .iter()
                .map(|class| format!("{class}\n"))
                .collect(),
        ),
    ];
    for (service, text) in services {
        zip.start_file(format!("META-INF/services/{service}"), options)
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    jar.to_string_lossy().into_owned()
}

/// Where the fixture records disposals, and the `-P` value that tells it.
fn marker(name: &str) -> (PathBuf, String) {
    let marker = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "plugin-host-{name}-{}.disposed",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);
    let option = format!("plugin:fixture:marker={}", marker.display());
    (marker, option)
}

fn disposed(marker: &Path) -> String {
    std::fs::read_to_string(marker).unwrap_or_default()
}

/// Whether the host process holds `jar` open.
#[cfg(target_os = "linux")]
fn holds_open(host: &Host, jar: &str) -> bool {
    std::fs::read_dir(format!("/proc/{}/fd", host.id()))
        .unwrap()
        .filter_map(|fd| std::fs::read_link(fd.unwrap().path()).ok())
        .any(|target| target == Path::new(jar))
}

fn ir_extensions(count: u32) -> Vec<(String, u32)> {
    vec![("org.jetbrains.kotlin.irGenerationExtension".into(), count)]
}

fn fixture_plugin(registrar: &str, plugin_id: &str, irs: u32) -> LoadedPlugin {
    LoadedPlugin {
        registrar: registrar.into(),
        plugin_id: plugin_id.into(),
        supports_k2: true,
        extensions: ir_extensions(irs),
        fir_extensions: vec![],
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn registrars_share_one_storage_and_each_reports_what_it_added() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("shared", &["fixture.First", "fixture.Second"]);
    let (_marker, option) = marker("shared");
    let mut host = start(&runtime, &env);
    // Second registers one more IR extension than it finds, so 2 means it saw First's.
    assert_eq!(
        host.load(&[jar], &[option]).unwrap(),
        [
            fixture_plugin("fixture.First", "fixture.first", 1),
            fixture_plugin("fixture.Second", "fixture.second", 2),
        ]
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn load_registrars_filters_to_requested_registrars_and_refuses_missing_names() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("filtered", &["fixture.First", "fixture.Second"]);
    let (_marker, option) = marker("filtered");
    let mut host = start(&runtime, &env);
    assert_eq!(
        host.load_registrars(
            std::slice::from_ref(&jar),
            &["fixture.Second".into()],
            std::slice::from_ref(&option),
        )
        .unwrap(),
        [fixture_plugin("fixture.Second", "fixture.second", 1)]
    );
    let err = host
        .load_registrars(&[jar], &["fixture.Missing".into()], &[option])
        .unwrap_err();
    assert_eq!(
        err,
        HostError::Plugin {
            message:
                "the plugin classpath does not declare the requested registrar(s): fixture.Missing"
                    .into()
        }
    );
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn unloading_disposes_the_registrars_resources_and_closes_the_jars() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("unload", &["fixture.First", "fixture.Second"]);
    let (marker, option) = marker("unload");
    let mut host = start(&runtime, &env);
    host.load(std::slice::from_ref(&jar), &[option]).unwrap();
    assert!(holds_open(&host, &jar));
    assert_eq!(disposed(&marker), "");
    host.unload().unwrap();
    // kotlinc's Disposer disposes the last registered first.
    assert_eq!(disposed(&marker), "second disposed\nfirst disposed\n");
    assert!(!holds_open(&host, &jar));
    host.unload().unwrap();
    assert_eq!(disposed(&marker), "second disposed\nfirst disposed\n");
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_failing_registrar_leaves_nothing_loaded_and_nothing_open() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("failing", &["fixture.First", "fixture.Failing"]);
    let (marker, option) = marker("failing");
    let mut host = start(&runtime, &env);
    let error = host
        .load(std::slice::from_ref(&jar), &[option])
        .unwrap_err();
    assert_eq!(
        error,
        HostError::Plugin {
            message: "java.lang.IllegalStateException: the failing fixture registrar fails (at \
                      fixture.Failing.registerExtensions(Registrars.kt:69))"
                .into()
        }
    );
    assert_eq!(disposed(&marker), "failing disposed\nfirst disposed\n");
    assert!(!holds_open(&host, &jar));
    assert_eq!(host.load(&[], &[]).unwrap(), []);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn loading_again_disposes_what_was_loaded_before() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("reload", &["fixture.First"]);
    let (marker, option) = marker("reload");
    let mut host = start(&runtime, &env);
    host.load(std::slice::from_ref(&jar), std::slice::from_ref(&option))
        .unwrap();
    assert_eq!(
        host.load(&[jar], &[option]).unwrap(),
        [fixture_plugin("fixture.First", "fixture.first", 1)]
    );
    assert_eq!(disposed(&marker), "first disposed\n");
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn stopping_the_host_disposes_what_is_loaded() {
    let (runtime, env) = runtime();
    let jar = fixture_jar("stop", &["fixture.First", "fixture.Second"]);
    let (marker, option) = marker("stop");
    let mut host = start(&runtime, &env);
    host.load(&[jar], &[option]).unwrap();
    drop(host);
    assert_eq!(disposed(&marker), "second disposed\nfirst disposed\n");
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and Metro"]
fn metro_reports_the_fir_extensions_its_registrar_configures() {
    let (runtime, env) = runtime_running_java(METRO_JAVA);
    let mut host = start(&runtime, &env);
    let plugins = host.load(&[metro()], &[]).unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(
        plugins[0].fir_extensions,
        [
            (
                "org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension",
                1
            ),
            (
                "org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension",
                1
            ),
            (
                "org.jetbrains.kotlin.fir.analysis.extensions.FirAdditionalCheckersExtension",
                1
            ),
            (
                "org.jetbrains.kotlin.fir.extensions.FirSupertypeGenerationExtension",
                2
            ),
            (
                "org.jetbrains.kotlin.fir.extensions.FirExtensionSessionComponent",
                1
            ),
        ]
        .map(|(extension, count)| (extension.to_string(), count))
    );
}

/// The all-open jar of the harness's release: SHA-256 and size.
const ALL_OPEN: &[(&str, &str, u64)] = &[
    (
        "2.4.21",
        "ec34a22a1914f4d102c1795a013729d39efbaa416adf7169da87747c614b9a40",
        21_625,
    ),
    (
        "2.5.0",
        "f537b08b45c806b71175067d98442b2558420bb4a5766a54e71a4cea885da22e",
        21_919,
    ),
];

fn all_open() -> String {
    static JAR: OnceLock<String> = OnceLock::new();
    JAR.get_or_init(|| {
        let (_, env) = runtime();
        let pin = pinned_plugin("kotlin-allopen-compiler-plugin-embeddable", ALL_OPEN);
        provision_artifact(
            &pin,
            "the plugin host test",
            &env,
            &Curl,
            &mut std::io::stderr(),
        )
        .unwrap_or_else(|error| panic!("{error}"))
        .to_string_lossy()
        .into_owned()
    })
    .clone()
}

fn demo(name: &str) -> ClassName {
    ClassName {
        package: "demo".into(),
        classes: vec![name.into()],
    }
}

fn class_type(class: ClassName, arguments: Vec<TypeArgument>) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class { class, arguments },
        nullable: false,
        annotations: vec![],
    }
}

fn function(name: &str) -> MemberHeader {
    MemberHeader {
        kind: MemberKind::Function,
        name: name.into(),
        visibility: Visibility::Public,
        modality: None,
        is_override: false,
        modifiers: Modifiers::default(),
        annotations: vec![],
        type_parameters: vec![],
        context_parameters: vec![],
        receiver: None,
        parameters: vec![],
        ty: None,
    }
}

fn property(name: &str) -> MemberHeader {
    MemberHeader {
        kind: MemberKind::Val,
        ..function(name)
    }
}

fn status(modality: Option<Modality>, is_override: bool) -> MemberStatus {
    MemberStatus {
        modality,
        is_override,
    }
}

fn classes(classes: &[ClassHeader]) -> ModuleHeaders {
    ModuleHeaders {
        classes: classes.to_vec(),
        callables: vec![],
    }
}

fn header(
    name: &str,
    kind: ClassKind,
    annotations: &[&str],
    supertypes: &[&str],
    functions: &[&str],
) -> ClassHeader {
    ClassHeader {
        name: demo(name),
        local_name: None,
        kind,
        visibility: Visibility::Public,
        modality: None,
        modifiers: Modifiers::default(),
        annotations: annotations
            .iter()
            .map(|name| AnnotationHeader::bare(demo(name)))
            .collect(),
        type_parameters: vec![],
        captured_type_parameters: vec![],
        supertypes: supertypes
            .iter()
            .map(|name| class_type(demo(name), vec![]))
            .collect(),
        members: functions.iter().map(|name| function(name)).collect(),
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and all-open"]
fn all_open_opens_the_classes_krusty_resolved_through_the_hosted_fir_session() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    host.load(
        &[all_open()],
        &["plugin:org.jetbrains.kotlin.allopen:annotation=demo.Open".into()],
    )
    .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    let mut opened = header("Service", ClassKind::Class, &["Open"], &[], &["run"]);
    opened.members.push(property("size"));
    let headers = [
        header("Open", ClassKind::Annotation, &[], &[], &[]),
        opened,
        header("Child", ClassKind::Class, &[], &["Service"], &[]),
        header("Plain", ClassKind::Class, &[], &[], &[]),
        header("OpenInterface", ClassKind::Interface, &["Open"], &[], &[]),
    ];
    let open = Some(Modality::Open);
    let statuses = host.fir_statuses(&classes(&headers)).unwrap().classes;
    assert_eq!(
        statuses,
        [
            ClassStatus {
                modality: None,
                members: vec![]
            },
            ClassStatus {
                modality: open,
                members: vec![status(open, false), status(open, false)]
            },
            ClassStatus {
                modality: open,
                members: vec![]
            },
            ClassStatus {
                modality: None,
                members: vec![]
            },
            ClassStatus {
                modality: None,
                members: vec![]
            },
        ]
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and all-open"]
fn all_open_follows_a_meta_annotation_of_a_classpath_annotation() {
    let (runtime, env) = runtime();
    let scratch = ScratchCache::new("meta-library");
    let library = scratch.0.join("classes");
    std::fs::create_dir_all(&library).unwrap();
    let source = scratch.0.join("Marked.kt");
    std::fs::write(
        &source,
        "package lib\nannotation class Meta\n@Meta annotation class Marked\n",
    )
    .unwrap();
    kotlinc(&runtime, &[stdlib(&runtime)], &library, &[&source], &[]);
    let mut host = start(&runtime, &env);
    host.load(
        &[all_open()],
        &["plugin:org.jetbrains.kotlin.allopen:annotation=lib.Meta".into()],
    )
    .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime), library]))
        .unwrap();
    let mut service = header("Service", ClassKind::Class, &[], &[], &[]);
    service.annotations = vec![AnnotationHeader::bare(ClassName {
        package: "lib".into(),
        classes: vec!["Marked".into()],
    })];

    let statuses = host.fir_statuses(&classes(&[service])).unwrap().classes;

    assert_eq!(
        statuses,
        [ClassStatus {
            modality: Some(Modality::Open),
            members: vec![]
        }]
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and all-open"]
fn all_open_follows_a_nested_meta_annotation_by_its_resolved_identity() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    host.load(
        &[all_open()],
        &["plugin:org.jetbrains.kotlin.allopen:annotation=demo.Open".into()],
    )
    .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    let mark = ClassName {
        package: "demo".into(),
        classes: vec!["Outer".into(), "Mark".into()],
    };
    let mut nested = header("Mark", ClassKind::Annotation, &["Open"], &[], &[]);
    nested.name = mark.clone();
    let mut service = header("Service", ClassKind::Class, &[], &[], &[]);
    service.annotations = vec![AnnotationHeader::bare(mark)];
    let headers = [
        header("Open", ClassKind::Annotation, &[], &[], &[]),
        header("Outer", ClassKind::Class, &[], &[], &[]),
        nested,
        service,
    ];
    let statuses = host.fir_statuses(&classes(&headers)).unwrap().classes;
    assert_eq!(statuses[3].modality, Some(Modality::Open));
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and all-open"]
fn all_open_gets_the_outer_class_of_a_nested_class_as_its_containing_class() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    host.load(
        &[all_open()],
        &["plugin:org.jetbrains.kotlin.allopen:annotation=demo.Open".into()],
    )
    .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    let mut inner = header("Inner", ClassKind::Class, &["Open"], &[], &["run"]);
    inner.name = ClassName {
        package: "demo".into(),
        classes: vec!["Outer".into(), "Inner".into()],
    };
    let headers = [
        header("Open", ClassKind::Annotation, &[], &[], &[]),
        header("Outer", ClassKind::Class, &[], &[], &[]),
        inner,
    ];
    let open = Some(Modality::Open);
    let statuses = host.fir_statuses(&classes(&headers)).unwrap().classes;
    assert_eq!(statuses[2].modality, open);
    assert_eq!(statuses[2].members, vec![status(open, false)]);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and all-open"]
fn a_nested_class_whose_outer_class_was_not_sent_is_refused_by_name() {
    let (runtime, env) = runtime();
    let mut host = start(&runtime, &env);
    host.load(
        &[all_open()],
        &["plugin:org.jetbrains.kotlin.allopen:annotation=demo.Open".into()],
    )
    .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    let mut inner = header("Inner", ClassKind::Class, &["Open"], &[], &[]);
    inner.name = ClassName {
        package: "demo".into(),
        classes: vec!["Outer".into(), "Inner".into()],
    };
    let headers = [header("Open", ClassKind::Annotation, &[], &[], &[]), inner];
    assert_eq!(
        host.fir_statuses(&classes(&headers)).unwrap_err(),
        HostError::Plugin {
            message:
                "the class demo/Outer.Inner is nested in demo/Outer, which krusty did not send"
                    .into()
        }
    );
}

/// A plugin whose status transformer makes every property and constructor annotated `demo.Override`
/// an `override`, a function annotated `demo.Open` `open`, and one annotated `demo.Hide` private.
const OVERRIDING_PLUGIN: &str = r#"@file:OptIn(
    org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class,
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
)
package fixture

import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.descriptors.Visibilities
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.declarations.FirConstructor
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirProperty
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.FirTypeParameterRef
import org.jetbrains.kotlin.fir.declarations.FirValueParameter
import org.jetbrains.kotlin.fir.declarations.impl.FirDeclarationStatusImpl
import org.jetbrains.kotlin.fir.extensions.FirDeclarationPredicateRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension
import org.jetbrains.kotlin.fir.extensions.predicate.DeclarationPredicate
import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider
import org.jetbrains.kotlin.fir.symbols.impl.FirClassLikeSymbol
import org.jetbrains.kotlin.fir.types.FirResolvedTypeRef
import org.jetbrains.kotlin.fir.types.FirTypeRef
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType
import org.jetbrains.kotlin.name.FqName

private val OVERRIDE = DeclarationPredicate.create { annotated(FqName("demo.Override")) }
private val OPEN = DeclarationPredicate.create { annotated(FqName("demo.Open")) }
private val HIDE = DeclarationPredicate.create { annotated(FqName("demo.Hide")) }
private val DESCRIBE = DeclarationPredicate.create { annotated(FqName("demo.Describe")) }

private fun show(type: FirTypeRef): String =
    if (type is FirResolvedTypeRef) "${type.coneType}" else "implicit"

private fun show(parameter: FirTypeParameterRef): String {
    val declared = parameter.symbol.fir
    return "${declared.variance.label}${declared.name} : ${declared.bounds.joinToString { show(it) }}"
}

private fun show(parameter: FirValueParameter): String = listOfNotNull(
    "vararg".takeIf { parameter.isVararg },
    "${parameter.name}: ${show(parameter.returnTypeRef)}",
    "=".takeIf { parameter.defaultValue != null },
    parameter.annotations.joinToString { "@${it.annotationTypeRef.coneType.classId}" }.takeIf { it.isNotEmpty() },
).joinToString(" ")

/** Everything the headers say about [function] and the class it is in. */
private fun describe(function: FirNamedFunction, owner: FirClassLikeSymbol<*>?): String {
    val declaring = owner?.fir as? FirRegularClass
    return listOf(
        "class <${declaring?.typeParameters?.joinToString { show(it) }}> : ${declaring?.superTypeRefs?.joinToString { show(it) }}",
        "context(${function.contextParameters.joinToString { show(it) }})",
        "fun <${function.typeParameters.joinToString { show(it) }}> ${function.receiverParameter?.typeRef?.let(::show)}.",
        "(${function.valueParameters.joinToString { show(it) }}): ${show(function.returnTypeRef)}",
    ).joinToString("\n")
}

class Overriding(session: FirSession) : FirStatusTransformerExtension(session) {
    override fun FirDeclarationPredicateRegistrar.registerPredicates() {
        register(OVERRIDE, OPEN, HIDE, DESCRIBE)
    }

    override fun needTransformStatus(declaration: FirDeclaration): Boolean =
        declaration !is FirRegularClass && listOf(OVERRIDE, OPEN, HIDE, DESCRIBE).any {
            session.predicateBasedProvider.matches(it, declaration)
        }

    override fun transformStatus(
        status: FirDeclarationStatus,
        function: FirNamedFunction,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus = when {
        // The host's refusal carries the message back, so the test reads what the plugin saw.
        session.predicateBasedProvider.matches(DESCRIBE, function) ->
            throw IllegalStateException(describe(function, containingClass))
        session.predicateBasedProvider.matches(HIDE, function) ->
            FirDeclarationStatusImpl(Visibilities.Private, status.modality)
        session.predicateBasedProvider.matches(OPEN, function) ->
            FirDeclarationStatusImpl(status.visibility, Modality.OPEN)
        else -> status
    }

    override fun transformStatus(
        status: FirDeclarationStatus,
        constructor: FirConstructor,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus = (status as FirDeclarationStatusImpl).apply { isOverride = true }

    override fun transformStatus(
        status: FirDeclarationStatus,
        property: FirProperty,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus = (status as FirDeclarationStatusImpl).apply { isOverride = true }
}

class OverridingFir : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +::Overriding
    }
}

class OverridingRegistrar : CompilerPluginRegistrar() {
    override val pluginId: String = "fixture.overriding"
    override val supportsK2: Boolean = true
    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        FirExtensionRegistrarAdapter.registerExtension(OverridingFir())
    }
}
"#;

fn overriding_host(name: &str) -> (Host, ScratchCache) {
    let (runtime, env) = runtime();
    let scratch = ScratchCache::new(name);
    let classes = scratch.0.join("classes");
    let services = classes.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.OverridingRegistrar\n",
    )
    .unwrap();
    let source = scratch.0.join("Overriding.kt");
    std::fs::write(&source, OVERRIDING_PLUGIN).unwrap();
    kotlinc(
        &runtime,
        &runtime.compiler_classpath,
        &classes,
        &[&source],
        &[],
    );

    let mut host = start(&runtime, &env);
    host.load(&[classes.to_string_lossy().into_owned()], &[])
        .unwrap();
    host.open_session(&session(&runtime, vec![stdlib(&runtime)]))
        .unwrap();
    (host, scratch)
}

/// The annotation classes the fixture reads, which a module that writes them declares.
fn marks() -> Vec<ClassHeader> {
    ["Override", "Open", "Hide", "Describe"]
        .map(|name| header(name, ClassKind::Annotation, &[], &[], &[]))
        .to_vec()
}

fn annotated(mut member: MemberHeader, annotation: &str) -> MemberHeader {
    member.annotations = vec![AnnotationHeader::bare(demo(annotation))];
    member
}

fn top_level(callable: MemberHeader) -> TopLevelHeader {
    TopLevelHeader {
        package: "demo".into(),
        callable,
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_status_transformer_reaches_members_constructors_and_top_level_callables() {
    let (mut host, _scratch) = overriding_host("overriding");
    let constructor = MemberHeader {
        kind: MemberKind::PrimaryConstructor,
        ..function("")
    };
    let mut service = header("Service", ClassKind::Class, &[], &[], &[]);
    service.members = vec![
        annotated(property("size"), "Override"),
        property("name"),
        // The fixture leaves a function marked only `Override` alone.
        annotated(function("run"), "Override"),
        annotated(constructor, "Override"),
    ];
    let statuses = host
        .fir_statuses(&ModuleHeaders {
            classes: [vec![service], marks()].concat(),
            callables: vec![
                top_level(annotated(function("opened"), "Open")),
                top_level(function("plain")),
            ],
        })
        .unwrap();
    assert_eq!(
        statuses.classes[..1],
        [ClassStatus {
            modality: None,
            members: vec![
                status(None, true),
                status(None, false),
                status(None, false),
                status(None, true),
            ]
        }]
    );
    assert_eq!(
        statuses.callables,
        [status(Some(Modality::Open), false), status(None, false)]
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_status_change_krusty_cannot_apply_is_refused_by_name() {
    let (mut host, _scratch) = overriding_host("hiding");
    let hidden = ModuleHeaders {
        classes: marks(),
        callables: vec![top_level(annotated(function("secret"), "Hide"))],
    };
    assert_eq!(
        host.fir_statuses(&hidden).unwrap_err(),
        HostError::Plugin {
            message:
                "the plugin changed `visibility` of demo.secret, which krusty does not apply yet"
                    .into()
        }
    );
}

fn typed(classifier: &str, arguments: Vec<TypeArgument>) -> TypeIdentity {
    let (package, name) = classifier.rsplit_once('.').unwrap();
    class_type(
        ClassName {
            package: package.into(),
            classes: vec![name.into()],
        },
        arguments,
    )
}

fn type_parameter(owner: TypeParameterOwner) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::TypeParameter {
            owner,
            index: 0,
            definitely_non_null: false,
        },
        nullable: false,
        annotations: vec![],
    }
}

fn nullable(ty: TypeIdentity) -> TypeIdentity {
    TypeIdentity {
        nullable: true,
        ..ty
    }
}

fn parameter(name: &str, ty: TypeIdentity) -> ParameterHeader {
    ParameterHeader {
        name: name.into(),
        ty,
        vararg: false,
        has_default: false,
        annotations: vec![],
    }
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn a_status_transformer_reads_the_declared_types_of_a_header() {
    let (mut host, _scratch) = overriding_host("describing");
    let class_parameter = || type_parameter(TypeParameterOwner::Class(demo("Holder")));
    let own = || type_parameter(TypeParameterOwner::Callable);
    let mut holder = header("Holder", ClassKind::Class, &[], &[], &[]);
    holder.type_parameters = vec![TypeParameterHeader {
        name: "T".into(),
        variance: Variance::Out,
        reified: false,
        bounds: vec![],
    }];
    holder.supertypes = vec![typed(
        "demo.Base",
        vec![TypeArgument::Invariant(class_parameter())],
    )];
    let mut probe = annotated(function("probe"), "Describe");
    probe.type_parameters = vec![TypeParameterHeader {
        name: "R".into(),
        variance: Variance::Invariant,
        reified: false,
        bounds: vec![typed(
            "kotlin.Comparable",
            vec![TypeArgument::Invariant(own())],
        )],
    }];
    probe.context_parameters = vec![parameter("scope", typed("kotlin.String", vec![]))];
    probe.receiver = Some(nullable(typed(
        "kotlin.collections.List",
        vec![TypeArgument::Star],
    )));
    let mut rest = parameter("rest", typed("kotlin.IntArray", vec![]));
    rest.vararg = true;
    let mut block = parameter(
        "block",
        TypeIdentity {
            annotations: vec![ClassName {
                package: "kotlin".into(),
                classes: vec!["ExtensionFunctionType".into()],
            }],
            ..typed(
                "kotlin.Function1",
                vec![
                    TypeArgument::Invariant(class_parameter()),
                    TypeArgument::Invariant(typed("kotlin.Unit", vec![])),
                ],
            )
        },
    );
    block.has_default = true;
    block.annotations = vec![AnnotationHeader::bare(demo("Mark"))];
    probe.parameters = vec![parameter("value", own()), rest, block];
    probe.ty = Some(nullable(typed(
        "kotlin.collections.Map",
        vec![
            TypeArgument::In(own()),
            TypeArgument::Out(class_parameter()),
        ],
    )));
    holder.members = vec![probe];
    let refusal = host
        .fir_statuses(&classes(&[vec![holder], marks()].concat()))
        .unwrap_err();
    let HostError::Plugin { message } = refusal else {
        panic!("{refusal:?}");
    };
    // The host appends where in the fixture the plugin threw.
    let (seen, _location) = message.rsplit_once(" (at ").expect("a thrown location");
    assert_eq!(
        seen,
        "java.lang.IllegalStateException: class <outT : kotlin/Any?> : demo/Base<T>\n\
         context(scope: kotlin/String)\n\
         fun <R : kotlin/Comparable<R>> kotlin/collections/List<*>?.\n\
         (value: R, vararg rest: kotlin/IntArray, block: T.() -> kotlin/Unit = @demo/Mark): \
         kotlin/collections/Map<in R, out T>?"
    );
}
