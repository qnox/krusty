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
    )
    val expected = listOf(
        "user message\nrequire(a != 1) { \"user message\" }\n        | |\n        | false\n        1\n",
        "\nrequire(Box(3).size == a + b * 2)\n        |      |    |  | | | |\n        |      |    |  | | | 4\n        |      |    |  | | 2\n        |      |    |  | 5\n        |      |    |  1\n        |      |    false\n        |      3\n        Box\n",
        "\nrequire(\"x\${a}y\" == name!!)\n        |   |    |  |\n        |   |    |  abc\n        |   |    false\n        |   1\n        x1y\n",
        "\nrequire(b.toString().length == 4)\n        | |          |      |\n        | |          |      false\n        | |          1\n        | 2\n        2\n",
    )
    return if (actual == expected) "OK" else "FAIL: " + actual.joinToString("§")
}
"#;

/// The classes krusty writes for `SOURCE` with the built-in Power-Assert drawing `kotlin.require`.
fn compile_with_rewrite(classpath: Vec<PathBuf>) -> Vec<(String, Vec<u8>)> {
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
    let inputs = [krusty::source::SourceInput::kotlin(SOURCE).with_file_stem("Main")];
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
    assert!(
        !diags.has_errors(),
        "krusty compiles the source: {:?}",
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic
                .message(krusty::diag::DiagnosticNames::Rendered)
                .into_owned())
            .collect::<Vec<_>>()
    );
    outputs
        .into_iter()
        .map(|(path, bytes)| (path.trim_end_matches(".class").to_string(), bytes))
        .collect()
}

#[test]
fn the_built_in_version_draws_the_forms_the_plugin_host_cannot_run() {
    let classpath = vec![common::stdlib_jar()];
    let classes = compile_with_rewrite(classpath.clone());
    let box_class = common::find_box_class(&classes).expect("a class with box()");
    let result = common::run_box(&classes, &box_class, &classpath);
    assert_eq!(result.as_deref(), Some("OK"));
}
