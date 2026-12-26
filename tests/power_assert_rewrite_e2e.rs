//! krusty's built-in Power-Assert, run on the JVM with no plugin host.
//!
//! PLATFORM-SPECIFIC: a JVM driver with a plugin host runs kotlinc's plugin jar instead, and that
//! host cannot yet run on the forms below, so they are not in the shared box regressions. The
//! expected messages are kotlinc 2.5.0's.

use std::path::PathBuf;

use krusty::plugins::cli::{PluginConfig, PluginOption, POWER_ASSERT_PLUGIN_ID};
use krusty::plugins::registry::{Activation, PluginRegistry};

use super::common;

const SOURCE: &str = r#"
fun message(block: () -> Unit): String =
    try {
        block()
        "no failure"
    } catch (e: IllegalArgumentException) {
        "${e.message}"
    }

const val NEVER = false
const val THREE = 3

class Box(val size: Int) {
    override fun toString() = "Box"
}

fun box(): String {
    val a = 1
    val b = 2
    val name: String? = "abc"
    val actual = listOf(
        message { require(a != 1) { "user message" } },
        message { require(Box(3).size == a + b * 2) },
        message { require("x${a}y" == name!!) },
        message { require(b.toString().length == 4) },
        message { require(NEVER) },
        message { require(a == THREE) },
        message { require(false) { "m" } },
    )
    val expected = listOf(
        "user message\nrequire(a != 1) { \"user message\" }\n        | |\n        | false\n        1\n",
        "\nrequire(Box(3).size == a + b * 2)\n        |      |    |  | | | |\n        |      |    |  | | | 4\n        |      |    |  | | 2\n        |      |    |  | 5\n        |      |    |  1\n        |      |    false\n        |      3\n        Box\n",
        "\nrequire(\"x\${a}y\" == name!!)\n        |   |    |  |\n        |   |    |  abc\n        |   |    false\n        |   1\n        x1y\n",
        "\nrequire(b.toString().length == 4)\n        | |          |      |\n        | |          |      false\n        | |          1\n        | 2\n        2\n",
        "\nrequire(NEVER)\n        |\n        false\n",
        "\nrequire(a == THREE)\n        | |  |\n        | |  3\n        | false\n        1\n",
        "m",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}
"#;

/// The classes krusty writes for `SOURCE` with the built-in Power-Assert drawing `kotlin.require`.
/// The classes, or every error.
fn compile_with_rewrite(
    source: &str,
    classpath: Vec<PathBuf>,
) -> Result<Vec<(String, Vec<u8>)>, Vec<String>> {
    let corpus = krusty::conformance::plugin_corpus::enabled_by("// WITH_POWER_ASSERT\n")
        .next()
        .expect("the Power-Assert corpus");
    let mut config = PluginConfig::none();
    let jar = corpus.plugin_jar().expect("the Power-Assert plugin jar");
    config.plugin_jars.push(jar.display().to_string());
    config.options.push(PluginOption {
        id: POWER_ASSERT_PLUGIN_ID.to_string(),
        key: "function".to_string(),
        value: "kotlin.require".to_string(),
    });
    let release = krusty::kotlin_version::environment_release().to_string();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "main",
        codegen_host: false,
        module_ir_host: false,
        reproduced_releases: &[release.as_str()],
    });
    assert!(!resolved.has_errors(), "the built-in version activates");
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem("Main")];
    let stems = ["Main".to_string()];
    let mut diags = krusty::diag::DiagSink::new();
    let outputs = common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(&classpath, Some(common::jdk_modules().as_path()));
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
            &krusty::features::Session::default(),
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp);
        krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
    });
    if diags.has_errors() {
        return Err(diags
            .diags
            .iter()
            .map(|diagnostic| {
                diagnostic
                    .message(krusty::diag::DiagnosticNames::Rendered)
                    .into_owned()
            })
            .collect());
    }
    Ok(outputs
        .into_iter()
        .map(|(path, bytes)| (path.trim_end_matches(".class").to_string(), bytes))
        .collect())
}

#[test]
fn the_built_in_version_draws_the_forms_the_plugin_host_cannot_run() {
    let classpath = vec![common::stdlib_jar()];
    let classes = compile_with_rewrite(SOURCE, classpath.clone()).expect("krusty compiles");
    let box_class = common::find_box_class(&classes).expect("a class with box()");
    let result = common::run_box(&classes, &box_class, &classpath);
    assert_eq!(result.as_deref(), Some("OK"));
}

/// kotlinc's plugin drops these messages without evaluating them, so they are not compiled.
#[test]
fn a_message_that_is_not_a_lambda_or_a_variable_is_rejected() {
    let source = r#"
fun lazyMsg() = "ref"

fun make(): () -> String = { "made" }

fun called(a: Int) {
    require(a == 2, make())
}

fun referenced(a: Int) {
    require(a == 2, ::lazyMsg)
}
"#;
    let errors = compile_with_rewrite(source, vec![common::stdlib_jar()]).err();
    let rejected =
        "krusty does not support Power-Assert of a message that is not a lambda or a variable yet";
    assert_eq!(
        errors,
        Some(vec![rejected.to_string(), rejected.to_string()])
    );
}
