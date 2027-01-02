//! Composable functions as krusty's KLIB writer records them: in the compiled calling convention
//! the Compose plugin gives them, which is what kotlinc's KLIB carries and what a consumer links
//! against.

use krusty::diag::DiagSink;
use krusty::klib::write::KlibPlatform;
use krusty::klib_writer::backend::KlibBackend;

use crate::common;

const LIBRARY: &str = "package lib

import androidx.compose.runtime.Composable

@Composable
fun Leaf(name: String) {}
";

/// The plugin selection and runtime KLIBs the `// WITH_COMPOSE` directive enables for Native.
fn compose_plugins(
    target: krusty::compilation_target::CompilationTarget,
) -> (
    krusty::plugins::registry::NativePlugins,
    Vec<std::path::PathBuf>,
) {
    use krusty::plugins::cli::{PluginConfig, PluginOption};
    use krusty::plugins::registry::{Activation, PluginRegistry};

    let corpus = krusty::conformance::plugin_corpus::enabled_by("// WITH_COMPOSE")
        .find(|corpus| corpus.plugin == "compose")
        .expect("the Compose corpus is selected by its directive");
    let mut config = PluginConfig::none();
    config.plugin_jars.push(
        corpus
            .plugin_jar()
            .expect("provision the Compose compiler plugin")
            .display()
            .to_string(),
    );
    for option in &corpus.options {
        let (key, value) = option
            .option
            .split_once('=')
            .expect("a plugin option is key=value");
        config.options.push(PluginOption {
            id: option.plugin_id.clone(),
            key: key.to_string(),
            value: value.to_string(),
        });
    }
    let supported = krusty::kotlin_version::KotlinVersion::supported()
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let reproduced_releases = supported.iter().map(String::as_str).collect::<Vec<_>>();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "lib",
        codegen_host: false,
        module_ir_host: krusty::plugins::registry::ModuleIrHost::Unsubstituted,
        reproduced_releases: &reproduced_releases,
    });
    let runtime = corpus
        .klib_runtime_libraries(target)
        .expect("provision the Compose runtime KLIBs");
    (resolved.native, runtime)
}

/// krusty's unpacked Native KLIB of the library `source`, compiled with the Compose plugin
/// against its runtime, under `work`.
fn krusty_library(work: &std::path::Path, source: &str) -> std::path::PathBuf {
    let (plugins, runtime) = compose_plugins(krusty::compilation_target::CompilationTarget::Native);
    let inputs = common::native_backend::native_library_inputs(&runtime)
        .expect("the Native stdlib KLIB is provisioned");
    let libraries = krusty::klib_libraries::KlibLibraries::open(&inputs)
        .expect("open the Native analysis KLIBs");
    let features = krusty::features::LangFeatures::from_source_in_environment(source);
    let mut diags = DiagSink::new();
    let stems = vec!["Lib".to_owned()];
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(source).with_file_stem("Lib")],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        )
        .with_native_plugins(plugins),
        &krusty::features::Session::new(features.clone(), "lib"),
        &mut diags,
    );
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(features.language_version()),
    )
    .with_native_target(krusty_native::NativeTarget::new(
        krusty_native::Arch::X86_64,
        krusty_native::Os::Linux,
    ))
    .expect("the official consumer targets Kotlin/Native linux_x64");
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let library = work.join("krusty-lib");
    for (entry, bytes) in entries {
        let path = library.join(entry);
        std::fs::create_dir_all(path.parent().expect("a KLIB entry has a parent"))
            .expect("create a KLIB entry directory");
        std::fs::write(path, bytes).expect("write a KLIB entry");
    }
    library
}

/// kotlinc-native's unpacked KLIB of the same library, built with the same plugin and runtime.
fn kotlinc_library(work: &std::path::Path, source: &str) -> std::path::PathBuf {
    let (_, runtime) = compose_plugins(krusty::compilation_target::CompilationTarget::Native);
    let corpus = krusty::conformance::plugin_corpus::enabled_by("// WITH_COMPOSE")
        .find(|corpus| corpus.plugin == "compose")
        .expect("the Compose corpus is selected by its directive");
    let mut options = vec!["-module-name".to_owned(), "lib".to_owned()];
    for library in &runtime {
        options.extend(["-l".to_owned(), library.display().to_string()]);
    }
    options.extend(
        corpus
            .compiler_arguments(
                source,
                krusty::kotlin_version::environment_release(),
                krusty::compilation_target::CompilationTarget::Native,
            )
            .expect("the Compose plugin loads on Kotlin/Native"),
    );
    let sources = work.join("kotlinc-sources");
    std::fs::create_dir_all(&sources).expect("create the library source directory");
    let path = sources.join("Lib.kt");
    std::fs::write(&path, source).expect("write the library source");
    let options = options.iter().map(String::as_str).collect::<Vec<_>>();
    common::kotlinc_native_library(&[path.as_path()], &options, &work.join("kotlinc-lib"))
}

/// kotlinc's own `klib dump-ir` of a library, with the source path it records left out.
fn dump_ir(library: &std::path::Path) -> String {
    common::klib_tool_output("dump-ir", library)
        .lines()
        .filter(|line| !krusty_test_support::jvm_launcher_banner::is_launcher_banner(line))
        .map(
            |line| match line.trim_start().strip_prefix("FILE fqName:") {
                Some(file) => format!(
                    "  FILE fqName:{}",
                    file.split(' ')
                        .next()
                        .expect("a FILE line names its package")
                ),
                None => without_signature_descriptions(line),
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}

/// The declaration lines of every top-level function in a `klib dump-ir`: each `FUN` line, with
/// the signature it is written under, and its parameters. A body holds the plugin's own IR, whose
/// nested lambdas and forms krusty does not reproduce line for line.
fn function_headers(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter(|line| {
            let declaration = line.trim_start();
            let indent = line.len() - declaration.len();
            (indent == 4 && declaration.starts_with("FUN "))
                || (indent == 6 && declaration.starts_with("VALUE_PARAMETER "))
        })
        .collect()
}

/// The class and function declarations of a dump, to the depth of a class member's parameters: what
/// a consumer links against. Fake overrides and compiler-generated members are the plugin's and the
/// frontend's, and both writers derive them alike.
fn declaration_headers(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter(|line| {
            let declaration = line.trim_start();
            let indent = line.len() - declaration.len();
            indent <= 8
                && !declaration.contains("FAKE_OVERRIDE")
                && !declaration.contains("LOCAL_FUNCTION")
                // A class's stability getter is the Compose plugin's class-stability work, which
                // is no part of how a member is declared.
                && !declaration.contains("$stableprop_getter")
                && ["CLASS ", "FUN ", "CONSTRUCTOR ", "VALUE_PARAMETER "]
                    .iter()
                    .any(|kind| declaration.starts_with(kind))
        })
        .collect()
}

/// [`assert_kotlinc_headers`], for a source whose composables are class members.
fn assert_kotlinc_declarations(source: &str, name: &str) {
    let work = common::scratch_dir()
        .expect("allocate the dump directory")
        .join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the dump directory");
    let krusty = krusty_library(&work, source);
    let kotlinc = kotlinc_library(&work, source);
    let krusty = dump_ir(&krusty);
    let kotlinc = dump_ir(&kotlinc);
    assert_eq!(declaration_headers(&krusty), declaration_headers(&kotlinc));
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

const MEMBERS: &str = "package lib

import androidx.compose.runtime.Composable

class Box {
    @Composable
    fun Show(name: String) {}
}
";

const GENERIC_MEMBER: &str = "package lib

import androidx.compose.runtime.Composable

interface Renderer<T> {
    @Composable
    fun render(value: T)
}

class StringRenderer : Renderer<String> {
    @Composable
    override fun render(value: String) {}
}
";

const LITERAL_DOLLAR_MEMBER: &str = "package lib

import androidx.compose.runtime.Composable

class `Owner$Literal` {
    @Composable
    fun Show(name: String) {}
}
";

const DEFAULTS: &str = "package lib

import androidx.compose.runtime.Composable

@Composable
fun Greet(name: String = \"x\", count: Int = 1) {}
";

const INLINE_COMPOSABLES: &str = "package lib

import androidx.compose.runtime.Composable

@Composable
inline fun Twice(content: @Composable () -> Unit) {
    content()
    content()
}
";

const RETURNED_LAMBDA: &str = "package lib

import androidx.compose.runtime.Composable

@Composable
fun Mark(text: String) {}

fun makeContent(text: String): @Composable () -> Unit = { Mark(text) }
";

const MEMBER_DEFAULTS: &str = "package lib

import androidx.compose.runtime.Composable

class Panel {
    @Composable
    fun Title(text: String = \"t\") {}
}
";

#[test]
fn a_composable_class_member_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(MEMBERS, "compose-klib-members");
}

#[test]
fn a_composable_member_with_defaults_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(MEMBER_DEFAULTS, "compose-klib-member-defaults");
}

/// kotlinc-native rejects a `$` in a class name, so no reference library exists to compare with:
/// the member is signed under the complete name its class is declared under.
#[test]
fn a_composable_member_of_a_class_named_with_a_dollar_keeps_the_class_name() {
    let work = common::scratch_dir()
        .expect("allocate the dump directory")
        .join("compose-klib-dollar-member");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the dump directory");
    let krusty = krusty_library(&work, LITERAL_DOLLAR_MEMBER);
    let headers = declaration_headers(&dump_ir(&krusty))
        .into_iter()
        .filter(|line| !line.trim_start().starts_with("VALUE_PARAMETER "))
        .map(|line| {
            line.trim_start()
                .split(" visibility:")
                .next()
                .unwrap_or(line)
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(
        headers,
        [
            "CLASS CLASS name:Owner$Literal signature:lib/Owner$Literal|[0] modality:FINAL",
            "CONSTRUCTOR signature:lib/Owner$Literal.<init>|[0]",
            "FUN name:Show signature:lib/Owner$Literal.Show|[0]",
        ]
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn a_composable_interface_member_and_its_override_are_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(GENERIC_MEMBER, "compose-klib-generic-member");
}

#[test]
fn an_inline_composable_function_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(INLINE_COMPOSABLES, "compose-klib-inline");
}

#[test]
fn a_function_returning_a_composable_lambda_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(RETURNED_LAMBDA, "compose-klib-returned-lambda");
}

#[test]
fn a_composable_with_defaults_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_declarations(DEFAULTS, "compose-klib-defaults");
}

/// `klib dump-ir` prints the same function declarations for `source` whether krusty or
/// kotlinc-native wrote the library: the name, the identity it is linked by and every parameter,
/// the composer, `$changed` and `$default` ones the plugin appended included.
fn assert_kotlinc_headers(source: &str, name: &str) {
    let work = common::scratch_dir()
        .expect("allocate the dump directory")
        .join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the dump directory");
    let krusty = krusty_library(&work, source);
    let kotlinc = kotlinc_library(&work, source);
    let krusty = dump_ir(&krusty);
    let kotlinc = dump_ir(&kotlinc);
    assert_eq!(function_headers(&krusty), function_headers(&kotlinc));
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn a_composable_function_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_headers(LIBRARY, "compose-klib-leaf");
}

const CALLBACKS: &str = "package lib

import androidx.compose.runtime.Composable

val log = ArrayList<String>()

@Composable
fun Leaf(name: String) {
    log.add(\"Leaf($name)\")
}

@Composable
fun Host(content: @Composable () -> Unit) {
    content()
}

@Composable
fun HostWithReceiver(label: String, content: @Composable String.() -> Unit) {
    label.content()
}
";

#[test]
fn a_composable_callback_parameter_is_declared_as_kotlinc_declares_it() {
    assert_kotlinc_headers(CALLBACKS, "compose-klib-callbacks");
}

/// The composer a restartable function declares as `Composer?` is used as the composer it always
/// is: a nullable value cast to the non-null type where a member is called on it or it is passed
/// to a non-null parameter, so a consumer lowering the library's body needs no flow proof.
#[test]
fn a_nullable_composer_is_cast_where_a_non_null_one_is_used() {
    let work = common::scratch_dir()
        .expect("allocate the dump directory")
        .join("compose-klib-composer-casts");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the dump directory");
    let krusty = krusty_library(&work, CALLBACKS);
    let dump = dump_ir(&krusty);
    let casts = dump
        .lines()
        .filter(|line| {
            line.contains("TYPE_OP type=androidx.compose.runtime.Composer ")
                && line
                    .contains("origin=IMPLICIT_CAST typeOperand=androidx.compose.runtime.Composer")
        })
        .count();
    // Per composable: the receiver of `startRestartGroup`, of `changed`/`changedInstance`, of
    // `endRestartGroup` and the `content` call's composer argument.
    assert!(casts >= 2, "{dump}");
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

/// `line` with each `|<description or hash>[` of a signature written `|[`: kotlinc's debug table
/// names a signature by its mangled description and a library without one by its hash, and the
/// consumer test proves each signature links.
fn without_signature_descriptions(line: &str) -> String {
    let mut rendered = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(bar) = rest.find('|') {
        rendered.push_str(&rest[..=bar]);
        rest = &rest[bar + 1..];
        let mut depth = 0usize;
        let end = rest.char_indices().find_map(|(index, char)| match char {
            '(' | '{' => {
                depth += 1;
                None
            }
            ')' | '}' => {
                depth = depth.saturating_sub(1);
                None
            }
            '[' if depth == 0 => Some(index),
            _ => None,
        });
        match end {
            Some(end) => rest = &rest[end..],
            None => break,
        }
    }
    rendered.push_str(rest);
    rendered
}

const CONSUMER: &str = r#"
import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine
import lib.Leaf

@Composable
fun Screen() {
    Leaf("first")
    Leaf("second")
}

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun main() {
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Screen() }
    composition.dispose()
    recomposer.cancel()
    print("OK")
}
"#;

/// kotlinc-native compiles composable code that calls the library's composable against the KLIB
/// krusty wrote, and the program runs the composition. The call links only if the library
/// declares the function with the composer, `$changed` and `$default` parameters kotlinc's own
/// compilation of the call passes.
#[test]
fn kotlinc_native_composes_a_call_of_a_krusty_written_composable() {
    let work = common::scratch_dir()
        .expect("allocate the consumer directory")
        .join("compose-klib-consumer");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the consumer directory");
    let library = krusty_library(&work, LIBRARY);
    let (_, runtime) = compose_plugins(krusty::compilation_target::CompilationTarget::Native);
    let corpus = krusty::conformance::plugin_corpus::enabled_by("// WITH_COMPOSE")
        .find(|corpus| corpus.plugin == "compose")
        .expect("the Compose corpus is selected by its directive");
    let mut options = Vec::new();
    for library in &runtime {
        options.extend(["-l".to_owned(), library.display().to_string()]);
    }
    options.extend(
        corpus
            .compiler_arguments(
                CONSUMER,
                krusty::kotlin_version::environment_release(),
                krusty::compilation_target::CompilationTarget::Native,
            )
            .expect("the Compose plugin loads on Kotlin/Native"),
    );
    let stdout =
        common::kotlinc_native_program_with_options(&[library.as_path()], &[], &options, CONSUMER);
    assert_eq!(stdout, "OK");
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}

/// krusty's unpacked Kotlin/Wasm-for-JS KLIB of the library `source`, compiled with the Compose
/// plugin against the target's stdlib and Compose runtime, under `work`. Panics when the target's
/// libraries are not provisioned.
fn krusty_wasm_library(
    work: &std::path::Path,
    source: &str,
    runtime: &[std::path::PathBuf],
    plugins: krusty::plugins::registry::NativePlugins,
) -> std::path::PathBuf {
    use krusty::compilation_target::CompilationTarget;
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(CompilationTarget::WasmJs)
        .expect("the Kotlin/Wasm stdlib KLIB is provisioned");
    let inputs = std::iter::once(KlibLibraryInput::platform_stdlib(
        stdlib,
        KlibStdlibSemantics::Wasm,
    ))
    .chain(runtime.iter().cloned().map(KlibLibraryInput::dependency))
    .collect::<Vec<_>>();
    let libraries = KlibLibraries::open(&inputs).expect("open the Wasm analysis KLIBs");
    let features = krusty::features::LangFeatures::from_source_in_environment(source);
    let mut diags = DiagSink::new();
    let stems = vec!["Lib".to_owned()];
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(source).with_file_stem("Lib")],
        krusty::frontend::PlatformProvider::new(
            CompilationTarget::WasmJs,
            Box::new(libraries.for_compilation()),
        )
        .with_native_plugins(plugins),
        &krusty::features::Session::new(features.clone(), "lib"),
        &mut diags,
    );
    let backend = KlibBackend::new(
        KlibPlatform::WasmJs,
        common::lane_klib_stamp(features.language_version()),
    );
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let library = work.join("krusty-lib");
    for (entry, bytes) in entries {
        let path = library.join(entry);
        std::fs::create_dir_all(path.parent().expect("a KLIB entry has a parent"))
            .expect("create a KLIB entry directory");
        std::fs::write(path, bytes).expect("write a KLIB entry");
    }
    library
}

/// kotlinc-wasm compiles composable code that calls the library's composable against the
/// Kotlin/Wasm KLIB krusty wrote, links it and runs the composition under Node.js: the writer is
/// shared with Wasm, so the library declares what that consumer's call passes there too.
#[test]
fn kotlinc_wasm_js_composes_a_call_of_a_krusty_written_composable() {
    use krusty::compilation_target::CompilationTarget;

    let target = CompilationTarget::WasmJs;
    let work = common::scratch_dir()
        .expect("allocate the consumer directory")
        .join("compose-klib-wasm-consumer");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the consumer directory");
    let (plugins, runtime) = compose_plugins(target);
    let library = krusty_wasm_library(&work, LIBRARY, &runtime, plugins);
    // The directive selects the Compose plugin and its runtime KLIBs, as it does for a corpus
    // program; the shared Wasm reference helper compiles, links and runs the program.
    let main = work.join("Main.kt");
    std::fs::write(&main, format!("// WITH_COMPOSE\n{CONSUMER}")).expect("write the consumer");
    let stdout = crate::reference_wasm_program::run_wasm_reference_program_with_libraries(
        target,
        &work,
        &[main],
        &[],
        &[library],
    )
    .expect("the Kotlin/Wasm reference compiler is provisioned")
    .unwrap_or_else(|failure| panic!("kotlinc-wasm rejected the consumer: {failure}"));
    assert_eq!(stdout.trim_end(), "OK");
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}
