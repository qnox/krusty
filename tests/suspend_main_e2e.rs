//! A `suspend fun main` gets kotlinc's launcher: a synthetic `main(String[])` that hands
//! `runSuspend` a generated function-object class, which calls the declared `main`.
//!
//! DIFFERENTIAL: the facade and the launcher class are byte-identical to kotlinc's, and the compiled
//! program starts through `main(String[])` as `java` starts it.
use super::common;

const PARAMETERLESS: &str = r#"suspend fun main() {
    println("OK")
}
"#;

const ARGUMENTS: &str = r#"suspend fun main(args: Array<String>) {
    println("OK" + args.size)
}
"#;

/// The launcher class is numbered after the unnamed classes `main` declares.
const AFTER_LAMBDAS: &str = r#"fun later(f: () -> Int) = f()

suspend fun main() {
    val first = object {}
    println("OK" + (later { 1 } + later { 2 }))
}
"#;

/// A private `main` is reached from the launcher class through the facade's accessor.
const PRIVATE: &str = r#"@file:JvmName("Renamed")

package p.q

suspend fun helper() {}

private suspend fun main() {
    helper()
    helper()
    println("OK")
}
"#;

/// The other top-level `suspend` declarations of the name hold ordinals before the launcher's,
/// while a member of a class numbers its own.
const OVERLOADED: &str = r#"suspend fun helper() {}

suspend fun main() {
    println("OK")
}

suspend fun String.main() {
    helper()
    helper()
}

suspend fun main(count: Int) {
    helper()
    helper()
    println(count)
}

class Holder {
    suspend fun main() {
        helper()
        helper()
    }
}
"#;

/// Compile `source` with krusty and start `class` as the `java` launcher does, through its
/// `public static main(String[])`, returning what the program printed.
fn launch(stem: &str, source: &str, class: &str, arguments: &[&str]) -> String {
    let work = common::scratch_dir().expect("a scratch directory");
    let out = work.join("out");
    let classes = common::compile_in_process(
        source,
        stem,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
    )
    .expect("krusty compiles the program");
    for (name, bytes) in &classes {
        let path = out.join(format!("{name}.class"));
        std::fs::create_dir_all(path.parent().expect("a class directory")).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let arguments = arguments
        .iter()
        .map(|argument| format!("\"{argument}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let driver = work.join("Launch.java");
    std::fs::write(
        &driver,
        format!(
            "public class Launch {{\n\
             public static void main(String[] unused) throws Exception {{\n\
             Class.forName(\"{class}\").getMethod(\"main\", String[].class)\n\
             .invoke(null, (Object) new String[] {{{arguments}}});\n\
             }}\n\
             }}\n"
        ),
    )
    .unwrap();
    let classpath = format!("{}:{}", out.display(), common::stdlib_jar().display());
    common::javac_run(
        &driver.to_string_lossy(),
        &classpath,
        &out.to_string_lossy(),
        "Launch",
    )
    .expect("a JVM to run the program")
}

#[test]
fn a_parameterless_suspend_main_is_kotlincs_launcher() {
    common::assert_classes_identical_to_kotlinc(
        "Start",
        PARAMETERLESS,
        &["StartKt", "StartKt$main$2"],
    );
    assert_eq!(launch("Start", PARAMETERLESS, "StartKt", &[]), "OK\n");
}

#[test]
fn a_suspend_main_with_arguments_keeps_them_in_the_launcher() {
    common::assert_classes_identical_to_kotlinc("Given", ARGUMENTS, &["GivenKt", "GivenKt$main$2"]);
    assert_eq!(launch("Given", ARGUMENTS, "GivenKt", &["a", "b"]), "OK2\n");
}

#[test]
fn the_launcher_is_numbered_after_mains_unnamed_classes() {
    common::assert_classes_identical_to_kotlinc("Counted", AFTER_LAMBDAS, &["CountedKt$main$4"]);
    assert_eq!(launch("Counted", AFTER_LAMBDAS, "CountedKt", &[]), "OK3\n");
}

#[test]
fn a_private_suspend_main_is_called_through_an_accessor() {
    common::assert_classes_identical_to_kotlinc(
        "Hidden",
        PRIVATE,
        &["p/q/Renamed", "p/q/Renamed$main$2"],
    );
    assert_eq!(launch("Hidden", PRIVATE, "p.q.Renamed", &[]), "OK\n");
}

#[test]
fn a_launcher_is_numbered_after_the_continuations_of_every_overload() {
    common::assert_classes_identical_to_kotlinc(
        "Overloaded",
        OVERLOADED,
        &["OverloadedKt", "OverloadedKt$main$4"],
    );
    assert_eq!(
        launch("Overloaded", OVERLOADED, "OverloadedKt", &[]),
        "OK\n"
    );
}

/// The launcher class is listed ahead of the classes the functions named `main` write, though the
/// facade's code meets them first, and behind their continuation classes.
const LISTED: &str = r#"suspend fun helper() {}
fun take(f: (Any) -> Unit) = f("K")

suspend fun main() {
    val first: suspend () -> Unit = { helper() }
    helper()
    first()
    take(::println)
}
"#;

#[test]
fn the_launcher_is_listed_after_continuations_and_ahead_of_mains_other_classes() {
    common::assert_classes_identical_to_kotlinc("Listed", LISTED, &["ListedKt"]);
    assert_eq!(launch("Listed", LISTED, "ListedKt", &[]), "K\n");
}

/// Two functions named `main`: the continuation class of one and the launcher class stand ahead of
/// the objects both declare.
const TWO_MAINS: &str = r#"suspend fun helper() {}

suspend fun main() {
    val first = object : Runnable {
        override fun run() {}
    }
    first.run()
    helper()
}

suspend fun main(text: String) {
    val second = object : Runnable {
        override fun run() {}
    }
    helper()
    second.run()
}
"#;

/// Without a launcher too: the continuation classes of one name come first.
const TWO_NAMESAKES: &str = r#"suspend fun helper() {}

suspend fun work() {
    val first: suspend () -> Unit = { helper() }
    first()
}

suspend fun work(text: String) {
    val second = object : Runnable {
        override fun run() {}
    }
    helper()
    second.run()
}
"#;

#[test]
fn the_launcher_is_listed_ahead_of_the_objects_of_every_main() {
    common::assert_classes_identical_to_kotlinc("Twice", TWO_MAINS, &["TwiceKt"]);
    assert_eq!(launch("Twice", TWO_MAINS, "TwiceKt", &[]), "");
}

#[test]
fn continuation_classes_of_one_name_are_listed_ahead_of_its_other_classes() {
    common::assert_classes_identical_to_kotlinc("Namesakes", TWO_NAMESAKES, &["NamesakesKt"]);
}
