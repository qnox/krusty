//! The sam-with-receiver program and its Java interfaces, shared by the suites that compile it with
//! krusty's native pass and with kotlinc's plugin in the plugin host.

use std::path::PathBuf;

use super::common;

/// Java interfaces, built by javac for both compilers: an annotated `Action<T>`, an unannotated
/// `Plain<T>`, an annotated `Overloaded` whose abstract method shares its name with a redeclared
/// `Object` method, an annotated `Puts` of two overloads of which its `Narrowed` subinterface leaves
/// one abstract, and static methods that call them.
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
            "Overloaded.java",
            "package j;\n\
             @WithReceiver\n\
             public interface Overloaded {\n\
             \x20   boolean equals(Object other);\n\
             \x20   boolean equals(String text);\n\
             }\n",
        ),
        (
            "Puts.java",
            "package j;\n\
             @WithReceiver\n\
             public interface Puts { void put(Integer number); void put(String text); }\n",
        ),
        (
            "Narrowed.java",
            "package j;\n\
             public interface Narrowed extends Puts { default void put(String text) {} }\n",
        ),
        (
            "Runner.java",
            "package j;\n\
             public final class Runner {\n\
             \x20   public static <T> void run(T target, Action<T> action) { action.execute(target); }\n\
             \x20   public static <T> void plain(T target, Plain<T> action) { action.execute(target); }\n\
             \x20   public static boolean accepts(Overloaded check) { return check.equals(\"abc\"); }\n\
             \x20   public static void put(Narrowed sink) { sink.put(7); }\n\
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
    if (!Runner.accepts { length == 3 }) return "overloaded"
    val shortest = Comparator<String> { a, b -> a.length - b.length }
    if (shortest.compare("ab", "a") != 1) return "comparator"
    if (Measure { length }.measure("four") != 4) return "measure"
    if (Inherited { length + 1 }.measure("four") != 5) return "inherited"
    if (ViaMeta { it.length }.measure("ab") != 2) return "meta"
    if (AnnotatedOverride { it.length }.measure("abc") != 3) return "override"
    if (Nothing0 { 7 }.make() != 7) return "nothing"
    if (Pair2 { extra -> length * extra }.combine("ab", 3) != 6) return "pair"
    var put = 0
    Runner.put { put = toInt() }
    if (put != 7) return "narrowed=$put"
    return "OK"
}
"#;
