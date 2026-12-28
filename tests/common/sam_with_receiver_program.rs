//! The sam-with-receiver program and its Java interfaces, shared by the suites that compile it with
//! krusty's native pass and with kotlinc's plugin in the plugin host.

use std::path::PathBuf;

use super::common;

/// Java interfaces, built by javac for both compilers: an annotated `Action<T>`, an unannotated
/// `Plain<T>`, and static methods that call them.
pub fn java_library() -> PathBuf {
    let sources = [
        (
            "WithReceiver.java",
            "package j;\n\
             @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)\n\
             public @interface WithReceiver {}\n",
        ),
        (
            "Action.java",
            "package j;\n@WithReceiver\npublic interface Action<T> { void execute(T target); }\n",
        ),
        (
            "Plain.java",
            "package j;\npublic interface Plain<T> { void execute(T target); }\n",
        ),
        (
            "Runner.java",
            "package j;\n\
             public final class Runner {\n\
             \x20   public static <T> void run(T target, Action<T> action) { action.execute(target); }\n\
             \x20   public static <T> void plain(T target, Plain<T> action) { action.execute(target); }\n\
             }\n",
        ),
    ]
    .map(|(name, text)| (name.to_string(), text.to_string()));
    common::javac_compile(&sources, &[])
        .map(|(dir, _)| dir)
        .expect("javac compiles the Java interfaces")
}

pub const MAIN: &str = r#"import j.*

@WithReceiver
annotation class Meta

@WithReceiver
fun interface Measure { fun measure(text: String): Int }

fun interface Inherited : Measure

@Meta
fun interface ViaMeta { fun measure(text: String): Int }

fun interface Unannotated { fun measure(text: String): Int }

@WithReceiver
fun interface AnnotatedOverride : Unannotated

@WithReceiver
fun interface Nothing0 { fun make(): Int }

@WithReceiver
fun interface Pair2 { fun combine(text: String, extra: Int): Int }

fun box(): String {
    var log = ""
    Runner.run("abc") { log += this + length }
    val action = Action<String> { log += length }
    action.execute("x")
    Runner.plain("p") { log += it }
    if (log != "abc31p") return "java=$log"
    if (Measure { length }.measure("four") != 4) return "measure"
    if (Inherited { length + 1 }.measure("four") != 5) return "inherited"
    if (ViaMeta { it.length }.measure("ab") != 2) return "meta"
    if (AnnotatedOverride { it.length }.measure("abc") != 3) return "override"
    if (Nothing0 { 7 }.make() != 7) return "nothing"
    if (Pair2 { extra -> length * extra }.combine("ab", 3) != 6) return "pair"
    return "OK"
}
"#;
