//! End-to-end checks for `krusty` CLI driving `krusty-plugin-host`.
//! Ignored by default because tests provision `kotlin-compiler-embeddable` and `power-assert`.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{power_assert_support, support};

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

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("krusty-cli-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn collect_classes(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        if !dir.exists() {
            return;
        }
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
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

pub(super) fn stdlib_jar(runtime: &krusty_plugin_host::HostRuntime) -> PathBuf {
    runtime
        .compiler_classpath
        .iter()
        .find(|entry| {
            entry
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("kotlin-stdlib-"))
        })
        .expect("kotlin-stdlib jar in host runtime")
        .clone()
}

pub(super) fn write_jar_from_dir(dir: &Path, jar_path: &Path) {
    let file = std::fs::File::create(jar_path).expect("create jar");
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    fn add(
        base: &Path,
        current: &Path,
        zip: &mut zip::ZipWriter<std::fs::File>,
        options: zip::write::SimpleFileOptions,
    ) {
        for entry in std::fs::read_dir(current).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                add(base, &path, zip, options);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                zip.start_file(rel, options).unwrap();
                zip.write_all(&std::fs::read(&path).unwrap()).unwrap();
            }
        }
    }
    add(dir, dir, &mut zip, options);
    zip.finish().unwrap();
}

fn strip_plugin_host_provisioning_line(stderr: &str, version: &str) -> String {
    let provisioning = format!(
        "info: compiling krusty's plugin host for kotlinc {version}, once; later builds reuse it\n"
    );
    stderr.replacen(&provisioning, "", 1)
}

/// The `box()` result of `source`, whose facade is `class`, compiled by kotlinc and by the krusty
/// CLI with power-assert over `require` and `powerassert.myAssert`, both asserted equal.
fn assert_power_assert_box_matches_kotlinc(name: &str, source: &str, class: &str) {
    let (runtime, env) = support::runtime();
    let power_assert_jar = power_assert_support::power_assert(&env);
    let version = support::kotlin_version();
    let root = temp_dir(name);
    let kotlinc_out = root.join("kotlinc");
    let krusty_out = root.join("krusty");
    std::fs::create_dir_all(&kotlinc_out).unwrap();
    std::fs::create_dir_all(&krusty_out).unwrap();

    let plugin_flag = format!("-Xplugin={power_assert_jar}");
    let opt1 = "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require";
    let opt2 = "plugin:org.jetbrains.kotlin.powerassert:function=powerassert.myAssert";
    support::kotlinc(
        &runtime,
        &[stdlib_jar(&runtime)],
        &kotlinc_out,
        &[Path::new(source)],
        &[
            OsStr::new(&plugin_flag),
            OsStr::new("-P"),
            OsStr::new(opt1),
            OsStr::new("-P"),
            OsStr::new(opt2),
        ],
    );
    let expected = crate::common::run_box(
        &collect_classes(&kotlinc_out),
        class,
        &[stdlib_jar(&runtime)],
    )
    .expect("kotlinc PowerAssert box() result");

    let output = Command::new(crate::common::krusty_binary())
        .args([
            &plugin_flag,
            "-P",
            opt1,
            "-P",
            opt2,
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib_jar(&runtime).display().to_string(),
            "-d",
            &krusty_out.display().to_string(),
            source,
        ])
        .output()
        .expect("run krusty CLI");
    assert!(
        output.status.success(),
        "krusty failed ({:?}):\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = crate::common::run_box(
        &collect_classes(&krusty_out),
        class,
        &[stdlib_jar(&runtime)],
    )
    .expect("krusty CLI PowerAssert box() result");
    assert_eq!(actual, expected);
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_runs_power_assert_plugin_and_matches_kotlinc() {
    assert_power_assert_box_matches_kotlinc(
        "power-assert",
        power_assert_arithmetic_source_path(),
        "powerassert.PowerAssertArithmeticKt",
    );
}

/// The module IR carries the file's properties to the plugin, and their initializers still run.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_runs_power_assert_over_a_file_with_properties_as_kotlinc_does() {
    let source = format!(
        "{}{}",
        krusty::toolchain::checkout_root(),
        "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertProperties.kt"
    );
    assert_power_assert_box_matches_kotlinc(
        "power-assert-properties",
        &source,
        "powerassert.PowerAssertPropertiesKt",
    );
}

/// The module IR carries primary constructors to the plugin, and the classes still construct.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_runs_power_assert_over_a_file_with_constructors_as_kotlinc_does() {
    let source = format!(
        "{}{}",
        krusty::toolchain::checkout_root(),
        "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertConstructors.kt"
    );
    assert_power_assert_box_matches_kotlinc(
        "power-assert-constructors",
        &source,
        "powerassert.PowerAssertConstructorsKt",
    );
}

/// The module IR carries annotations to the plugin, and the program still runs as kotlinc's.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_runs_power_assert_over_annotated_declarations_as_kotlinc_does() {
    let source = format!(
        "{}{}",
        krusty::toolchain::checkout_root(),
        "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertAnnotations.kt"
    );
    assert_power_assert_box_matches_kotlinc(
        "power-assert-annotations",
        &source,
        "powerassert.PowerAssertAnnotationsKt",
    );
}

/// The module IR names a dependency's constructor, and the plugin's calls of it still construct.
#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_runs_power_assert_over_dependency_constructor_calls_as_kotlinc_does() {
    let source = format!(
        "{}{}",
        krusty::toolchain::checkout_root(),
        "/crates/krusty-plugin-host/tests/fixtures/module_ir/PowerAssertLibraryConstructors.kt"
    );
    assert_power_assert_box_matches_kotlinc(
        "power-assert-library-constructors",
        &source,
        "powerassert.PowerAssertLibraryConstructorsKt",
    );
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_cli_refuses_hosted_fir_plugin_with_exit_code_3_and_emits_nothing() {
    let (runtime, _env) = support::runtime();
    let version = support::kotlin_version();
    let root = temp_dir("fir-refusal");
    let plugin_src = root.join("FirPlugin.kt");
    let plugin_classes = root.join("plugin-classes");
    let plugin_jar = root.join("fir-plugin.jar");
    let user_src = root.join("Main.kt");
    let out_dir = root.join("out");
    std::fs::create_dir_all(&plugin_classes).unwrap();
    std::fs::create_dir_all(&out_dir).unwrap();

    std::fs::write(
        &plugin_src,
        r#"@file:OptIn(org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class)
package fixture
import org.jetbrains.kotlin.backend.common.extensions.IrGenerationExtension
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext
import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.ir.declarations.IrModuleFragment

class FixtureIr : IrGenerationExtension {
    override fun generate(moduleFragment: IrModuleFragment, pluginContext: IrPluginContext) {}
}

class FixtureDecl(session: FirSession) : FirDeclarationGenerationExtension(session)

class FixtureFirRegistrar : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +::FixtureDecl
    }
}

class FixtureRegistrar : CompilerPluginRegistrar() {
    override val pluginId: String = "fixture.fir"
    override val supportsK2: Boolean = true
    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        IrGenerationExtension.registerExtension(FixtureIr())
        FirExtensionRegistrarAdapter.registerExtension(FixtureFirRegistrar())
    }
}
"#,
    )
    .unwrap();

    support::kotlinc(
        &runtime,
        &runtime.compiler_classpath,
        &plugin_classes,
        &[&plugin_src],
        &[],
    );
    let services_dir = plugin_classes.join("META-INF/services");
    std::fs::create_dir_all(&services_dir).unwrap();
    std::fs::write(
        services_dir.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.FixtureRegistrar\n",
    )
    .unwrap();
    write_jar_from_dir(&plugin_classes, &plugin_jar);

    std::fs::write(&user_src, "package test\nfun box(): String = \"ok\"\n").unwrap();
    let output = Command::new(crate::common::krusty_binary())
        .args([
            &format!("-Xplugin={}", plugin_jar.display()),
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib_jar(&runtime).display().to_string(),
            "-d",
            &out_dir.display().to_string(),
            &user_src.display().to_string(),
        ])
        .output()
        .expect("run krusty CLI with FIR plugin");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "stderr:\n{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        strip_plugin_host_provisioning_line(&stderr, &version),
        format!(
            concat!(
                "info: krusty: '{}' declares a compiler plugin krusty does not implement; ",
                "the module-IR host runs it unmodified.\n",
                "error: krusty's CLI plugin host cannot run FIR extension ",
                "`org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension` ",
                "from `fixture.fir` yet; only IR generation plugins and status transformers are supported\n",
            ),
            plugin_jar.display(),
        )
    );
    assert!(collect_classes(&out_dir).is_empty());
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable and power-assert"]
fn krusty_cli_refuses_unsupported_ir_body_under_power_assert_with_exit_code_3_and_emits_nothing() {
    let (runtime, env) = support::runtime();
    let power_assert_jar = power_assert_support::power_assert(&env);
    let version = support::kotlin_version();
    let root = temp_dir("ir-refusal");
    let user_src = root.join("Generic.kt");
    let out_dir = root.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(
        &user_src,
        "package test\nfun <T> id(x: T): T = x\nfun box(): String = \"ok\"\n",
    )
    .unwrap();

    let output = Command::new(crate::common::krusty_binary())
        .args([
            &format!("-Xplugin={power_assert_jar}"),
            "-P",
            "plugin:org.jetbrains.kotlin.powerassert:function=kotlin.require",
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib_jar(&runtime).display().to_string(),
            "-d",
            &out_dir.display().to_string(),
            &user_src.display().to_string(),
        ])
        .output()
        .expect("run krusty CLI with unsupported IR");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "stderr:\n{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        strip_plugin_host_provisioning_line(&stderr, &version),
        format!(
            concat!(
                "info: krusty: '{plugin}' declares a compiler plugin krusty does not implement; ",
                "the module-IR host runs it unmodified.\n",
                "{path}:2:1: error: compiler plugins cannot run on this code yet: ",
                "krusty's plugin IR does not cover the type parameters of `id`\n",
                "fun <T> id(x: T): T = x\n",
                "^^^^^^^^^^^^^^^^^^^^^^^\n",
            ),
            plugin = power_assert_jar,
            path = user_src.display()
        )
    );
    assert!(collect_classes(&out_dir).is_empty());
}

/// A status-only plugin: every class annotated `demo.Open`, and every member of one, is `open`.
const OPENING_PLUGIN: &str = r#"@file:OptIn(org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class)
package fixture

import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.declarations.FirConstructor
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.declarations.FirProperty
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.impl.FirDeclarationStatusImpl
import org.jetbrains.kotlin.fir.extensions.FirDeclarationPredicateRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension
import org.jetbrains.kotlin.fir.extensions.predicate.DeclarationPredicate
import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider
import org.jetbrains.kotlin.fir.symbols.impl.FirClassLikeSymbol
import org.jetbrains.kotlin.name.FqName

private val OPEN = DeclarationPredicate.create { annotated(FqName("demo.Open")) }
private val OVERRIDING = DeclarationPredicate.create { annotated(FqName("demo.Overriding")) }

private fun open(status: FirDeclarationStatus) =
    FirDeclarationStatusImpl(status.visibility, Modality.OPEN).apply { isOverride = status.isOverride }

class Opening(session: FirSession) : FirStatusTransformerExtension(session) {
    override fun FirDeclarationPredicateRegistrar.registerPredicates() {
        register(OPEN, OVERRIDING)
    }

    // A member asks through its class, which the transformer is given.
    override fun needTransformStatus(declaration: FirDeclaration): Boolean =
        declaration !is FirConstructor

    override fun transformStatus(
        status: FirDeclarationStatus,
        regularClass: FirRegularClass,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus =
        if (session.predicateBasedProvider.matches(OPEN, regularClass)) open(status) else status

    override fun transformStatus(
        status: FirDeclarationStatus,
        function: FirNamedFunction,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus = when {
        session.predicateBasedProvider.matches(OPEN, function) -> open(status)
        session.predicateBasedProvider.matches(OVERRIDING, function) ->
            FirDeclarationStatusImpl(status.visibility, status.modality).apply { isOverride = true }
        else -> status
    }

    override fun transformStatus(
        status: FirDeclarationStatus,
        property: FirProperty,
        containingClass: FirClassLikeSymbol<*>?,
        isLocal: Boolean,
    ): FirDeclarationStatus =
        if (session.predicateBasedProvider.matches(OPEN, property)) open(status) else status
}

class OpeningFir : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +::Opening
    }
}

class OpeningRegistrar : CompilerPluginRegistrar() {
    override val pluginId: String = "fixture.opening"
    override val supportsK2: Boolean = true
    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        FirExtensionRegistrarAdapter.registerExtension(OpeningFir())
    }
}
"#;

/// Compiles only when the annotated declarations are `open`.
const OPENED_SOURCE: &str = r#"package demo

annotation class Open
annotation class Overriding

interface Suffixed {
    fun suffix(): String
}

@Open
class Service {
    @Open
    fun run(): String = "base"
    @Open
    val name: String = "base"
}

class Child : Service() {
    override fun run(): String = "O"
    override val name: String get() = "K"
}

enum class Mode : Suffixed {
    On {
        override fun suffix(): String = ""
    }
}

/** Local classes: kotlinc matches a predicate on the class and not on its members. */
fun local(): String {
    @Open
    class Base {
        @Overriding
        fun unmatched(): String = ""
    }
    class Derived : Base()
    val anonymous = object : Suffixed {
        override fun suffix(): String = ""
    }
    val entry: Suffixed = Mode.On
    return Derived().unmatched() + anonymous.suffix() + entry.suffix()
}

fun box(): String {
    val service: Service = Child()
    return service.run() + service.name + local()
}
"#;

/// The plugin makes this function an `override` of nothing.
const ORPHAN_SOURCE: &str = r#"package demo

annotation class Overriding

class Alone {
    @Overriding
    fun suffix(): String = ""
}
"#;

/// The errors in `stderr`, each with its file named without the directory.
fn errors(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| line.contains(": error: "))
        .map(|line| line[line.rfind('/').map_or(0, |slash| slash + 1)..].to_string())
        .collect()
}

#[test]
#[ignore = "downloads kotlin-compiler-embeddable"]
fn krusty_cli_applies_a_hosted_status_transformer_as_kotlinc_does() {
    let (runtime, _env) = support::runtime();
    let version = support::kotlin_version();
    let root = temp_dir("fir-status");
    let plugin_src = root.join("Opening.kt");
    let plugin_classes = root.join("plugin-classes");
    let plugin_jar = root.join("opening.jar");
    let user_src = root.join("Main.kt");
    let kotlinc_out = root.join("kotlinc");
    let krusty_out = root.join("krusty");
    for dir in [&plugin_classes, &kotlinc_out, &krusty_out] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(&plugin_src, OPENING_PLUGIN).unwrap();
    support::kotlinc(
        &runtime,
        &runtime.compiler_classpath,
        &plugin_classes,
        &[&plugin_src],
        &[],
    );
    let services = plugin_classes.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    std::fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "fixture.OpeningRegistrar\n",
    )
    .unwrap();
    write_jar_from_dir(&plugin_classes, &plugin_jar);
    std::fs::write(&user_src, OPENED_SOURCE).unwrap();
    let plugin_flag = format!("-Xplugin={}", plugin_jar.display());

    support::kotlinc(
        &runtime,
        &[stdlib_jar(&runtime)],
        &kotlinc_out,
        &[&user_src],
        &[OsStr::new(&plugin_flag)],
    );
    let output = Command::new(crate::common::krusty_binary())
        .args([
            &plugin_flag,
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib_jar(&runtime).display().to_string(),
            "-d",
            &krusty_out.display().to_string(),
            &user_src.display().to_string(),
        ])
        .output()
        .expect("run krusty CLI with a status plugin");
    assert!(
        output.status.success(),
        "krusty failed ({:?}):\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let run = |out: &Path| {
        crate::common::run_box(
            &collect_classes(out),
            "demo.MainKt",
            &[stdlib_jar(&runtime)],
        )
        .expect("box() result")
    };
    assert_eq!(run(&kotlinc_out), "OK");
    assert_eq!(run(&krusty_out), "OK");

    let orphan = root.join("Orphan.kt");
    std::fs::write(&orphan, ORPHAN_SOURCE).unwrap();
    let kotlinc = support::kotlinc_output(
        &runtime,
        &[stdlib_jar(&runtime)],
        &kotlinc_out,
        &[&orphan],
        &[OsStr::new(&plugin_flag)],
    );
    let krusty = Command::new(crate::common::krusty_binary())
        .args([
            &plugin_flag,
            &format!("-Xkotlin-reference-version={version}"),
            "-cp",
            &stdlib_jar(&runtime).display().to_string(),
            "-d",
            &krusty_out.display().to_string(),
            &orphan.display().to_string(),
        ])
        .output()
        .expect("run krusty CLI with a status plugin");
    assert_eq!(kotlinc.status.code(), Some(1));
    assert_eq!(krusty.status.code(), Some(1));
    let expected = ["Orphan.kt:7:9: error: 'suffix' overrides nothing."];
    assert_eq!(errors(&kotlinc.stderr), expected);
    assert_eq!(errors(&krusty.stderr), expected);
}
