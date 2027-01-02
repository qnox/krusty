//! Where the Compose plugin creates a composable singleton depends on the release that bundles it:
//! from the 2.5 family in the property's getter on the first read, before that in the
//! `ComposableSingletons` class initializer. Every class krusty emits must equal the plugin
//! kotlinc 2.5.0 bundles, byte for byte.

use std::path::PathBuf;

use super::common;

const SOURCE: &str = r#"package screens

import androidx.compose.runtime.Composable

@Composable
fun Label(text: String) {
    println(text)
}

@Composable
fun Frame(content: @Composable () -> Unit) {
    content()
}

@Composable
fun Screen() {
    Frame { Label("one") }
    Frame {
        Label("two")
        Label("three")
    }
}
"#;

fn classpath() -> Vec<PathBuf> {
    let mut jars =
        krusty::toolchain::compose_runtime_jars().expect("the Compose runtime is provisioned");
    jars.push(common::stdlib_jar());
    jars
}

/// Every class krusty writes for `SOURCE` with the Compose plugin of `release`'s distribution,
/// under that release's language settings.
fn krusty_classes(
    release: krusty::kotlin_version::KotlinVersion,
    lib: &std::path::Path,
    source: &str,
) -> Vec<(String, Vec<u8>)> {
    use krusty::plugins::cli::PluginConfig;
    use krusty::plugins::registry::{Activation, PluginRegistry};
    let mut config = PluginConfig::none();
    config.plugin_jars.push(
        lib.join("compose-compiler-plugin.jar")
            .display()
            .to_string(),
    );
    let releases = [release.to_string()];
    let reproduced_releases = releases.iter().map(String::as_str).collect::<Vec<_>>();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "main",
        codegen_host: false,
        module_ir_host: krusty::plugins::registry::ModuleIrHost::Absent,
        reproduced_releases: &reproduced_releases,
    });
    assert!(
        !resolved.has_errors(),
        "the Compose plugin of {release} is reproduced: {:?}",
        resolved
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message())
            .collect::<Vec<_>>()
    );
    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        krusty::language_version::LanguageVersion::default_for(release),
        None,
        &[],
    )
    .expect("release settings");
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem("Screens")];
    let stems = ["Screens".to_string()];
    let mut diags = krusty::diag::DiagSink::new();
    let outputs = common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(&classpath(), Some(common::jdk_modules().as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone()).expect("JVM provider"),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            krusty::frontend::PlatformProvider::new(
                krusty::compilation_target::CompilationTarget::Jvm,
                platform,
            )
            .with_native_plugins(resolved.native),
            &krusty::features::Session::from(settings.features.clone()),
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp)
            .with_pre_release_metadata(settings.features.is_pre_release())
            .with_metadata_version(Some(
                krusty::language_version::LanguageVersion::default_for(release).metadata_version(),
            ))
            .with_class_major(None);
        krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
    });
    assert!(
        !diags.has_errors(),
        "krusty compiles the source under {release}: {}",
        diags.render("Screens.kt", source)
    );
    outputs
        .into_iter()
        .map(|(path, bytes)| (path.trim_end_matches(".class").to_string(), bytes))
        .collect()
}

/// Every class file under `dir`, by its path relative to `root` without the extension.
fn class_tree(
    root: &std::path::Path,
    dir: &std::path::Path,
) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut classes = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("read the output directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            classes.extend(class_tree(root, &path));
        } else if path
            .extension()
            .is_some_and(|extension| extension == "class")
        {
            let name = path
                .strip_prefix(root)
                .expect("under the root")
                .with_extension("")
                .display()
                .to_string();
            classes.insert(name, std::fs::read(&path).expect("read the class"));
        }
    }
    classes
}

/// The classes kotlinc `release` writes for `SOURCE`, and the ones krusty writes, by name.
fn assert_release_matches_kotlinc(release: krusty::kotlin_version::KotlinVersion, source: &str) {
    let name = release.to_string();
    let lib = common::kotlinc_server::kotlinc_lib_for_release(&name)
        .unwrap_or_else(|| panic!("kotlinc {name} is provisioned"));
    let scratch = common::scratch_dir().expect("a scratch directory");
    let main = scratch.join("Screens.kt");
    std::fs::write(&main, source).expect("write the source");
    let out = scratch.join("kotlinc");
    let joined = classpath()
        .iter()
        .map(|entry| entry.display().to_string())
        .collect::<Vec<_>>()
        .join(":");
    let arguments = vec![
        format!(
            "-Xplugin={}",
            lib.join("compose-compiler-plugin.jar").display()
        ),
        "-cp".to_string(),
        joined,
        "-d".to_string(),
        out.display().to_string(),
        main.display().to_string(),
    ];
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&name, &arguments)
            .unwrap_or_else(|| panic!("kotlinc {name} runs"));
    assert_eq!(code, 0, "kotlinc {name} rejected the source: {diagnostics}");

    let krusty = krusty_classes(release, &lib, source)
        .into_iter()
        .filter(|(_, bytes)| bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]))
        .collect::<Vec<_>>();
    let reference = class_tree(&out, &out);
    let mut written = krusty
        .iter()
        .map(|(class, _)| class.as_str())
        .collect::<Vec<_>>();
    written.sort_unstable();
    let mut expected = reference.keys().map(String::as_str).collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(written, expected, "the classes of {name}");
    for (class, bytes) in &krusty {
        assert!(
            reference[class.as_str()] == *bytes,
            "{class} differs from kotlinc {name}"
        );
    }
}

/// The 2.4 family's initializer shape is compared by the `singletonLambdas` conformance fixture.
#[test]
fn composable_singletons_are_created_in_the_getter_from_2_5() {
    assert_release_matches_kotlinc(krusty::kotlin_version::KotlinVersion::V2_5_0, SOURCE);
}

#[test]
fn a_composable_result_function_evaluates_omitted_defaults() {
    let source = r#"package screens

import androidx.compose.runtime.Composable

@Composable
fun title(count: Int, suffix: String = "items", next: Int = count + 1): String = "$count/$next $suffix"

@Composable
fun show() {
    val before = title(2)
    println(before)
    val after = title(3, "pages", 8)
    println(after)
}
"#;
    assert_release_matches_kotlinc(krusty::kotlin_version::environment_release(), source);
}

/// A lambda reads a local of the function that writes it. kotlinc takes the local's stability and
/// its initializer into the call's `$changed` bits, so a value that no recomposition changes is
/// passed as static whatever computed it.
#[test]
fn a_captured_local_argument_carries_kotlincs_changed_bits() {
    let source = r#"package screens

import androidx.compose.runtime.Composable

@Composable
fun Items(items: List<String>) {
    println(items)
}

@Composable
fun Entries(entries: Map<String, Int>) {
    println(entries)
}

fun host(content: @Composable () -> Unit) {
    val unused = 1
}

fun screen() {
    val items = listOf("x", "y")
    val base = 1
    val entries = mapOf("k" to base)
    val none = emptyList<String>()
    host {
        Items(items)
        Entries(entries)
        Items(none)
    }
}
"#;
    assert_release_matches_kotlinc(krusty::kotlin_version::environment_release(), source);
}

/// An inline composable function is emitted without a group, trace markers or `$dirty`: its body
/// reads `$changed` itself and evaluates an omitted default in place.
#[test]
fn an_inline_composable_function_is_emitted_as_kotlinc_emits_it() {
    const INLINE: &str = r#"package screens

import androidx.compose.runtime.Composable

@Composable
fun Leaf(n: Int) {
    println(n)
}

@Composable
inline fun Twice(content: @Composable () -> Unit) {
    content()
    content()
}

@Composable
inline fun Show(n: Int = 7) {
    Leaf(n)
}

"#;
    assert_release_matches_kotlinc(krusty::kotlin_version::environment_release(), INLINE);
}
