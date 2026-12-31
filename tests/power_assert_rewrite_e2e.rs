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

const LOGIC_AND_MEMBERS: &str = r#"
fun message(block: () -> Unit): String =
    try {
        block()
        "no failure"
    } catch (e: IllegalArgumentException) {
        "${e.message}"
    }

var calls = 0

fun yes(): Boolean {
    calls++
    return true
}

fun no(): Boolean {
    calls++
    return false
}

object Limits {
    val low = 3
}

class Holder(val size: Int) {
    fun own() = this

    fun explicit() = message { require(this.size == 2) }

    fun implicit() = message { require(own().size == size + Limits.low) }
}

fun box(): String {
    val a = 1
    val b = 2
    val actual = listOf(
        message { require(a == 1 && b == 1) },
        message { require(a == 2 && b == 1) },
        message { require(a == 2 || b == 1) },
        message { require(a == 1 || b == 1) },
        message { require(a == 1 && b == 2 && no()) },
        message { require(no() || no() || yes() && no()) },
        message { require((a == 2 || yes()) && b == 1) { "with a message" } },
        Holder(1).explicit(),
        Holder(1).implicit(),
        message { with("abc") { require(length > 5) } },
        "calls: $calls",
    )
    val expected = listOf(
        "\nrequire(a == 1 && b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | true\n        1\n",
        "\nrequire(a == 2 && b == 1)\n        | |\n        | false\n        1\n",
        "\nrequire(a == 2 || b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | false\n        1\n",
        "no failure",
        "\nrequire(a == 1 && b == 2 && no())\n        | |       | |       |\n        | |       | |       false\n        | |       | true\n        | |       2\n        | true\n        1\n",
        "\nrequire(no() || no() || yes() && no())\n        |       |       |        |\n        |       |       |        false\n        |       |       true\n        |       false\n        false\n",
        "with a message\nrequire((a == 2 || yes()) && b == 1) { \"with a message\" }\n         | |       |         | |\n         | |       |         | false\n         | |       |         2\n         | |       true\n         | false\n         1\n",
        "\nrequire(this.size == 2)\n        |    |    |\n        |    |    false\n        |    1\n        Holder@\n",
        "\nrequire(own().size == size + Limits.low)\n        |     |    |  |    |        |\n        |     |    |  |    |        3\n        |     |    |  |    4\n        |     |    |  1\n        |     |    false\n        |     1\n        Holder@\n",
        "\nrequire(length > 5)\n        |      |\n        |      false\n        3\n",
        "calls: 6",
    )
    val shown = actual.map { it.replace(Regex("@[0-9a-f]+"), "@") }
    return if (shown == expected) "OK" else "FAIL: " + shown.joinToString("@@@")
}
"#;

/// The classes krusty writes for `source` with the built-in Power-Assert drawing
/// `kotlin.require`, or every error.
fn compile_with_rewrite(
    source: &str,
    classpath: Vec<PathBuf>,
) -> Result<Vec<(String, Vec<u8>)>, Vec<String>> {
    compile_with_rewrite_of(source, classpath, &["kotlin.require"])
}

/// [`compile_with_rewrite`] drawing the calls of `functions`.
fn compile_with_rewrite_of(
    source: &str,
    classpath: Vec<PathBuf>,
    functions: &[&str],
) -> Result<Vec<(String, Vec<u8>)>, Vec<String>> {
    let corpus = krusty::conformance::plugin_corpus::enabled_by("// WITH_POWER_ASSERT\n")
        .next()
        .expect("the Power-Assert corpus");
    let mut config = PluginConfig::none();
    let jar = corpus.plugin_jar().expect("the Power-Assert plugin jar");
    config.plugin_jars.push(jar.display().to_string());
    config
        .options
        .extend(functions.iter().map(|function| PluginOption {
            id: POWER_ASSERT_PLUGIN_ID.to_string(),
            key: "function".to_string(),
            value: function.to_string(),
        }));
    let release = krusty::kotlin_version::environment_release().to_string();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "main",
        codegen_host: false,
        module_ir_host: krusty::plugins::registry::ModuleIrHost::Absent,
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

fn assert_box_ok(source: &str) {
    let classpath = vec![common::stdlib_jar()];
    let classes = compile_with_rewrite(source, classpath.clone()).expect("krusty compiles");
    let box_class = common::find_box_class(&classes).expect("a class with box()");
    let result = common::run_box(&classes, &box_class, &classpath);
    assert_eq!(result.as_deref(), Some("OK"));
}

#[test]
fn the_built_in_version_draws_the_forms_the_plugin_host_cannot_run() {
    assert_box_ok(SOURCE);
}

#[test]
fn the_built_in_version_draws_logic_in_members_and_lambdas() {
    assert_box_ok(LOGIC_AND_MEMBERS);
}

const CAPTURING_MESSAGES: &str = r#"
fun first(error: IllegalArgumentException) = "${error.message}".substringBefore('\n')

class Outer(val name: String) {
    fun own(n: Int): String {
        try {
            require(n > 0) { name }
        } catch (e: IllegalArgumentException) {
            return first(e)
        }
        return "no failure"
    }

    inner class Inner {
        fun outer(n: Int): String {
            try {
                require(n > 0) { name }
            } catch (e: IllegalArgumentException) {
                return first(e)
            }
            return "no failure"
        }
    }
}

fun local(n: Int): String {
    val word = "local"
    class Holder {
        fun held(m: Int): String {
            try {
                require(m > 0) { word }
            } catch (e: IllegalArgumentException) {
                return first(e)
            }
            return "no failure"
        }
    }
    return Holder().held(n)
}

fun box(): String {
    val outer = Outer("outer")
    val actual = listOf(outer.own(0), outer.Inner().outer(0), local(0))
    return if (actual == listOf("outer", "outer", "local")) "OK" else "FAIL: $actual"
}
"#;

#[test]
fn a_message_reads_what_its_class_captures() {
    assert_box_ok(CAPTURING_MESSAGES);
}

/// kotlinc's plugin drops these messages without evaluating them. A dropped function reference
/// would still leave its class behind, so it is not compiled.
#[test]
fn a_dropped_message_that_declares_a_function_is_rejected() {
    let source = r#"
fun lazyMsg() = "ref"

fun referenced(a: Int) {
    require(a == 2, ::lazyMsg)
}
"#;
    let errors = compile_with_rewrite(source, vec![common::stdlib_jar()]).err();
    let rejected =
        "krusty does not support Power-Assert of a dropped message that declares a function yet";
    assert_eq!(errors, Some(vec![rejected.to_string()]));
}

/// Which of a function's overloads kotlinc would take depends on their declaration order when a
/// string fits more than one.
#[test]
fn a_call_that_fits_several_string_overloads_is_rejected() {
    let source = r#"
package checks

fun check(condition: Boolean) {}

fun check(condition: Boolean, message: Comparable<String>) {}

fun check(condition: Boolean, message: String) {}

fun called(a: Int) {
    check(a == 2)
}
"#;
    let errors =
        compile_with_rewrite_of(source, vec![common::stdlib_jar()], &["checks.check"]).err();
    let rejected =
        "krusty does not support Power-Assert of a function with several message overloads yet";
    assert_eq!(errors, Some(vec![rejected.to_string()]));
}

/// An overload that takes something a string is not leaves the string one as the only choice.
#[test]
fn an_overload_that_takes_no_string_does_not_compete() {
    let source = r#"
package checks

fun check(condition: Boolean) {}

fun check(condition: Boolean, message: Int) {}

fun check(condition: Boolean, message: String) {
    if (!condition) throw IllegalStateException(message)
}

fun box(): String {
    val a = 1
    return try {
        check(a == 2)
        "passed"
    } catch (e: IllegalStateException) {
        if (e.message == "\ncheck(a == 2)\n      | |\n      | false\n      1\n") "OK" else "${e.message}"
    }
}
"#;
    let classes = compile_with_rewrite_of(source, vec![common::stdlib_jar()], &["checks.check"])
        .expect("the string overload is selected");
    let classpath = [common::stdlib_jar()];
    let box_class = common::find_box_class(&classes).expect("a class with box()");
    let result = common::run_box(&classes, &box_class, &classpath);
    assert_eq!(result.as_deref(), Some("OK"));
}

/// Calls compared class for class with kotlinc's plugin, with and without a message literal.
const DIAGRAMS_ONLY: &str = r#"
fun total(count: Int) {
    require(count == 3)
}

fun both(a: Int, b: Int) {
    require(a == 2 && b == 1)
}

fun either(a: Int, b: Int) {
    require(a == 2 || b == 1)
}

fun checked(value: Any, other: Any) {
    require(value is String)
    require(value !is Int)
    require((other as String).length > 2)
}

fun mutable(value: Any) {
    require((value as MutableList<*>).size > 0)
}

fun narrowed(value: Any) {
    require(value is String && value.length > 2)
}

fun narrowedCast(value: Any) {
    require(value is String && (value as String).length > 2)
}

class Holder(val count: Int) {
    fun doubled(): Int = count * 2
}

fun Holder.positive() {
    require(count > 0)
}

fun Holder.large() {
    require(doubled() > 2 && this.count > 1)
}

const val NO = false

fun named(n: Int) {
    require(if (n > 0) NO else n < -1)
}

fun chosen(n: Int) {
    require(if (n > 0) n > 1 else n < -1)
    require(if (n > 0) true else n < -1)
    require(when { n > 0 -> n > 1; else -> n < -1 })
}

fun contained(n: Int, known: List<Int>, text: String) {
    require(n in known)
    require(n !in known)
    require(!(n in known))
    require("a" in text)
}

fun worded(count: Int) {
    require(count == 3) { "count was $count" }
}

fun wordedEither(a: Int, b: Int) {
    val name = "b"
    require(a == 2 || b == 1) { "a was $a, $name was $b" }
}
"#;

#[test]
fn the_built_in_version_writes_the_bytes_the_plugin_writes() {
    let classpath = vec![common::stdlib_jar()];
    let plugin =
        super::compiler_plugin_fixture::kotlinc_plugin_jar("power-assert-compiler-plugin.jar");
    let kotlinc_options = [
        format!("-Xplugin={}", plugin.display()),
        "-P".to_string(),
        format!("plugin:{POWER_ASSERT_PLUGIN_ID}:function=kotlin.require"),
    ];
    let reference = common::compare_with_kotlinc_plugin(
        "Main",
        DIAGRAMS_ONLY,
        "MainKt",
        &classpath,
        "1.8",
        &kotlinc_options,
    )
    .expect("the reference compiler");
    let classes = compile_with_rewrite(DIAGRAMS_ONLY, classpath).expect("krusty compiles");
    let written = classes
        .iter()
        .find(|(name, _)| name == "MainKt")
        .map(|(_, bytes)| bytes);
    assert!(
        written == Some(&reference.reference_bytes),
        "MainKt must be byte-identical to kotlinc's:\n{}",
        reference.reference
    );
}

#[test]
fn an_inline_or_member_function_of_the_module_is_rejected() {
    let inline = r#"
package demo

inline fun checked(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}

fun total(count: Int) {
    checked(count == 3) { "three" }
}
"#;
    let member = r#"
package demo

object Checks {
    fun checked(condition: Boolean, message: () -> String) {
        if (!condition) throw IllegalStateException(message())
    }
}

fun total(count: Int) {
    Checks.checked(count == 3) { "three" }
}
"#;
    let classpath = vec![common::stdlib_jar()];
    assert_eq!(
        compile_with_rewrite_of(inline, classpath.clone(), &["demo.checked"]).err(),
        Some(vec![
            "krusty does not support Power-Assert of an inline function of this module yet"
                .to_string()
        ])
    );
    assert_eq!(
        compile_with_rewrite_of(member, classpath, &["demo.Checks.checked"]).err(),
        Some(vec![
            "krusty does not support Power-Assert of a call with a receiver yet".to_string()
        ])
    );
}

/// A function's overloads are one set, whether the module or a dependency declares each.
#[test]
fn the_overload_with_a_message_may_be_declared_apart_from_the_called_function() {
    let library = common::kotlinc_library(
        r#"
package demo

fun libraryMessage(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}

fun moduleMessage(condition: Boolean) {
    if (!condition) throw IllegalStateException("no diagram")
}
"#,
    )
    .expect("the reference compiler");
    let source = r#"
package demo

fun libraryMessage(condition: Boolean) {
    if (!condition) throw IllegalStateException("no diagram")
}

fun moduleMessage(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}

fun shown(block: () -> Unit): String =
    try {
        block()
        "passed"
    } catch (e: IllegalStateException) {
        "${e.message}"
    }

fun box(): String {
    val a = 1
    val fromLibrary = shown { libraryMessage(a == 2) }
    val fromModule = shown { moduleMessage(a == 3) }
    val expected = "\nlibraryMessage(a == 2)\n               | |\n               | false\n               1\n"
    val other = "\nmoduleMessage(a == 3)\n              | |\n              | false\n              1\n"
    return if (fromLibrary == expected && fromModule == other) "OK" else "FAIL: $fromLibrary$fromModule"
}
"#;
    let classpath = vec![library, common::stdlib_jar()];
    let classes = compile_with_rewrite_of(
        source,
        classpath.clone(),
        &["demo.libraryMessage", "demo.moduleMessage"],
    )
    .expect("krusty compiles");
    let box_class = common::find_box_class(&classes).expect("a class with box()");
    let result = common::run_box(&classes, &box_class, &classpath);
    assert_eq!(result.as_deref(), Some("OK"));
}

/// A dependency's assert function that is not inline, so the message lambda is a method of its own.
const NOT_INLINE: &str = r#"
import demo.checked

fun total(count: Int) {
    checked(count == 3)
}

fun worded(count: Int) {
    checked(count == 3) { "count was $count" }
}
"#;

#[test]
fn a_function_that_is_not_inline_is_rewritten_to_the_bytes_the_plugin_writes() {
    let library = common::kotlinc_library(
        r#"
package demo

fun checked(condition: Boolean) {
    if (!condition) throw IllegalStateException("no diagram")
}

fun checked(condition: Boolean, message: () -> String) {
    if (!condition) throw IllegalStateException(message())
}
"#,
    )
    .expect("the reference compiler");
    let classpath = vec![library, common::stdlib_jar()];
    let plugin =
        super::compiler_plugin_fixture::kotlinc_plugin_jar("power-assert-compiler-plugin.jar");
    let kotlinc_options = [
        format!("-Xplugin={}", plugin.display()),
        "-P".to_string(),
        format!("plugin:{POWER_ASSERT_PLUGIN_ID}:function=demo.checked"),
    ];
    let reference = common::compare_with_kotlinc_plugin(
        "Main",
        NOT_INLINE,
        "MainKt",
        &classpath,
        "1.8",
        &kotlinc_options,
    )
    .expect("the reference compiler");
    let classes =
        compile_with_rewrite_of(NOT_INLINE, classpath, &["demo.checked"]).expect("krusty compiles");
    let written = classes
        .iter()
        .find(|(name, _)| name == "MainKt")
        .map(|(_, bytes)| bytes);
    assert!(
        written == Some(&reference.reference_bytes),
        "MainKt must be byte-identical to kotlinc's:\n{}",
        reference.reference
    );
}
