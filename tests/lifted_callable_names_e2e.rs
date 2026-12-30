//! The names of the methods lambdas and local functions are lifted into, as kotlinc's
//! `LocalDeclarationsLowering` writes them.
//!
//! A lifted method is named after the declarations around it (`measure$scale$unit`,
//! `measure$lambda$1$inner`). Lambdas and local functions whose name is already taken share one
//! numbered sequence per class and outermost declaration name, in source order: overloads share
//! it, constructors and `init` blocks share `_init_`, and a lambda spliced at an inline call site
//! still takes its number. A suspend lambda becomes a class of its own and takes none.
//!
//! Every lambda numbers what it contains on its own, local functions nested in it included, and
//! spells a lambda among them as a bare number (`one$lambda$0$1$0`, `one$lambda$0$lf$0`); a local
//! function opens no numbering of its own (`one$loc$lambda$1`). The methods follow kotlinc's
//! order: local functions as their enclosing body (a lambda's body is one) finishes, nested bodies
//! first; then the declared members' lambdas, each nested lambda before the one around it; then
//! the lambdas of each local function.

use super::common;

const SOURCE: &str = include_str!("box_regressions/liftedCallablesRun.kt");

/// Classes whose lifted methods match kotlinc's one for one.
const CLASSES: &[&str] = &[
    "LiftedNamesKt",
    "Gauge",
    "LiftedNamesKt$holder$Local",
    "LiftedNamesKt$holder$anon$1",
];

/// One class's lifted methods: its name, then kotlinc's and krusty's sorted declarations.
type LiftedMethods = (String, Vec<String>, Vec<String>);

/// Each class's lifted methods (private static, `$` in the name) from both compilers, as sorted
/// `javap` declarations.
fn lifted_methods(classes: &[&str]) -> Option<Vec<LiftedMethods>> {
    lifted_methods_of(SOURCE, classes)
}

/// [`lifted_methods`] of the program `source`.
fn lifted_methods_of(source: &str, classes: &[&str]) -> Option<Vec<LiftedMethods>> {
    let dir = common::scratch_dir()?;
    let reference_dir = dir.join("ref");
    let ours_dir = dir.join("out");
    std::fs::create_dir_all(&reference_dir).ok()?;
    std::fs::create_dir_all(&ours_dir).ok()?;
    let source_path = dir.join("LiftedNames.kt");
    std::fs::write(&source_path, source).ok()?;
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
        source_path.to_string_lossy().into_owned(),
    ])?;
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let emitted =
        common::compile_in_process_metadata_cp(source, "LiftedNames", &[common::stdlib_jar()])
            .expect("krusty compiles the lifted callables");
    for (name, bytes) in &emitted {
        std::fs::write(ours_dir.join(format!("{name}.class")), bytes).ok()?;
    }
    let methods = |root: &std::path::Path, class: &str| {
        let dump = common::javap(&["-p", "-cp", &root.to_string_lossy(), class])?;
        let mut methods = dump
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("private static") && line.contains('('))
            .filter(|line| line.contains('$'))
            .map(str::to_string)
            .collect::<Vec<_>>();
        methods.sort();
        Some(methods)
    };
    let mut out = Vec::new();
    for class in classes {
        out.push((
            class.to_string(),
            methods(&reference_dir, class)?,
            methods(&ours_dir, class)?,
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    Some(out)
}

#[test]
fn lifted_methods_take_kotlincs_names() {
    let Some(classes) = lifted_methods(CLASSES) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in classes {
        assert!(!reference.is_empty(), "{class}: kotlinc lifted something");
        assert_eq!(
            ours, reference,
            "{class}: lifted methods differ from kotlinc"
        );
    }
}

/// A suspend lambda takes no number, so the lambda after it is `values$lambda$0`. The suspend
/// lambda's own body still sits on a static here (its class is a separate mechanism), so only
/// kotlinc's methods are required.
#[test]
fn a_suspend_lambda_takes_no_number() {
    let Some(classes) = lifted_methods(&["Deferred"]) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in classes {
        assert!(!reference.is_empty(), "{class}: kotlinc lifted something");
        for method in &reference {
            assert!(
                ours.contains(method),
                "{class}: krusty lacks kotlinc's {method}; it has {ours:?}"
            );
        }
    }
}

/// A Java SAM adapter is the next callable in the enclosing sequence. Inside a lambda that is a
/// bare number (`nested$lambda$0$1`); inside a function or local function it is `lambda$N`.
#[test]
fn sam_adapters_share_the_enclosing_lambda_sequence() {
    let source = "fun top(xs: java.util.stream.Stream<String>) {\n\
            \x20   xs.forEach { it.length }\n\
            }\n\
            fun nested(xs: java.util.stream.Stream<String>) {\n\
            \x20   val outer = {\n\
            \x20       xs.forEach { it.length }\n\
            \x20   }\n\
            \x20   outer()\n\
            }\n\
            fun inLocal(xs: java.util.stream.Stream<String>) {\n\
            \x20   fun loc() {\n\
            \x20       xs.forEach { it.length }\n\
            \x20   }\n\
            \x20   loc()\n\
            }\n\
            fun two(xs: java.util.stream.Stream<String>, ys: java.util.stream.Stream<String>) {\n\
            \x20   val outer = {\n\
            \x20       xs.forEach { it.length }\n\
            \x20       ys.forEach { it.length }\n\
            \x20   }\n\
            \x20   outer()\n\
            }\n\
            fun adapt(xs: java.util.stream.Stream<String>, f: (String) -> Unit) {\n\
            \x20   xs.forEach(f)\n\
            }\n\
            fun adaptLocal(xs: java.util.stream.Stream<String>) {\n\
            \x20   val f: (String) -> Unit = { it.length }\n\
            \x20   xs.forEach(f)\n\
            }\n\
            fun adaptInside(xs: java.util.stream.Stream<String>, f: (String) -> Unit) {\n\
            \x20   val outer = { xs.forEach(f) }\n\
            \x20   outer()\n\
            }\n\
            fun ref(xs: java.util.stream.Stream<String>) {\n\
            \x20   xs.forEach(::show)\n\
            }\n\
            fun show(s: String) { s.length }\n\
            class Box {\n\
            \x20   fun read(xs: java.util.stream.Stream<String>) {\n\
            \x20       xs.forEach { it.length }\n\
            \x20   }\n\
            }\n";
    let classes = common::classes_against_kotlinc_module(&[("SamAdapterNames.kt", source)]);
    for class in ["SamAdapterNamesKt", "Box"] {
        let (reference, krusty) = classes
            .method_declarations(class)
            .unwrap_or_else(|| panic!("both compilers write {class}"));
        let lambdas = |methods: Vec<String>| {
            methods
                .into_iter()
                .filter(|method| method.contains("$lambda$"))
                .collect::<Vec<_>>()
        };
        let mut reference = lambdas(reference);
        let mut krusty = lambdas(krusty);
        reference.sort();
        krusty.sort();
        assert_eq!(krusty, reference, "{class}: SAM adapter names");
    }
}

#[test]
fn projected_sam_literal_uses_the_method_result_convention() {
    let source = r#"fun accept(xs: java.util.stream.Stream<String>, seen: (String) -> Unit) {
    xs.forEach { seen(it) }
}

fun box(): String {
    var seen = ""
    accept(java.util.stream.Stream.of("O", "K")) { seen += it }
    return seen
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("ProjectedSamResult.kt", source)]);
    let (reference, krusty) = classes
        .method_declarations("ProjectedSamResultKt")
        .expect("both compilers write ProjectedSamResultKt");
    assert_eq!(krusty, reference);
}

#[test]
fn lambdas_number_and_order_their_nested_callables_like_kotlinc() {
    let src = "import kotlin.reflect.KProperty\n\
         class Cell(private val stored: Int) {\n\
         \x20   operator fun getValue(owner: Any?, property: KProperty<*>): Int = stored\n\
         }\n\
         fun invokeBlock(block: () -> Int): Int = block()\n\
         class Rack {\n\
         \x20   fun one(): Int {\n\
         \x20       val f = invokeBlock {\n\
         \x20           val delegated by Cell(8)\n\
         \x20           fun lf(): Int = invokeBlock { 3 }\n\
         \x20           fun lf2(): Int = 4\n\
         \x20           invokeBlock { invokeBlock { 1 } } + invokeBlock { 2 } +\n\
         \x20               lf() + lf2() + delegated\n\
         \x20       }\n\
         \x20       fun loc(): Int = invokeBlock { 5 }\n\
         \x20       return f + loc() + invokeBlock { 6 }\n\
         \x20   }\n\
         \x20   fun two(): Int = invokeBlock {\n\
         \x20       fun lf(): Int = 7\n\
         \x20       invokeBlock { lf() }\n\
         \x20   }\n\
         }\n";
    common::assert_classes_identical_to_kotlinc("LiftedLambdaNames", src, &["Rack"]);
}

/// Each local class and anonymous object numbers its members' lambdas on its own, from zero, though
/// the file's other top-level declarations write objects with a same-named member: the compiler
/// reads a file one top-level declaration at a time, and the objects of two of them took one
/// sequence, so `get$lambda$1` and `get$lambda$2` followed `get$lambda$0`.
#[test]
fn each_local_class_numbers_its_own_lambdas_across_top_level_declarations() {
    let source = "interface Box { fun get(): Any }\n\
        class Holder { fun a(): Box = object : Box { override fun get(): Any { val f = { 1 }; return f() } } }\n\
        fun top(): Box = object : Box { override fun get(): Any { val f = { 2 }; return f() } }\n\
        fun local(): Box {\n\
        \x20   class L : Box { override fun get(): Any { val f = { 3 }; return f() } }\n\
        \x20   return L()\n\
        }\n\
        object Q { val b = object : Box { override fun get(): Any { val f = { 4 }; return f() } } }\n";
    let classes = common::classes_against_kotlinc_module(&[("ObjectLambdas.kt", source)]);
    for class in [
        "Holder$a$1",
        "ObjectLambdasKt$top$1",
        "ObjectLambdasKt$local$L",
        "Q$b$1",
    ] {
        let (reference, krusty) = classes
            .method_declarations(class)
            .unwrap_or_else(|| panic!("both compilers write {class}"));
        assert_eq!(krusty, reference, "{class}: kotlinc's methods");
    }
}

/// kotlinc spells every segment of a lifted name as a Java identifier: a backticked function's
/// lambdas and a backticked local function replace each character that is not a Unicode letter or
/// an ASCII digit with `_`, while the declared function keeps its name. The Arabic-Indic digit and
/// Roman numeral distinguish kotlinc's predicate from Rust's broader `char::is_alphanumeric`.
#[test]
fn a_reference_an_inline_call_takes_numbers_like_a_local_function() {
    let source =
        include_str!("box_regressions/aReferenceAnInlineCallTakesNumbersLikeALocalFunction.kt");
    let Some(classes) = lifted_methods_of(source, &["LiftedNamesKt"]) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in classes {
        assert!(!reference.is_empty(), "{class}: kotlinc lifted something");
        assert_eq!(ours, reference, "{class}");
    }
}

/// The same rule through the standard library's inline comparators and `sortedBy`: function,
/// property and bound references, each name counted once before it takes a number.
#[test]
fn a_reference_a_library_inline_call_takes_numbers_like_a_local_function() {
    let source = r#"class Word(val text: String) {
    val size: Int get() = text.length
    fun last(): Char = text[text.length - 1]
}

fun length(text: String): Int = text.length

class Shift(val by: Int) {
    fun of(text: String): Int = by * text.length
}

fun sorted(): Boolean {
    val words = listOf("ccc", "a", "bb")
    var reads = 0
    fun shift(): Shift {
        reads++
        return Shift(-1)
    }
    var out = words.sortedWith(compareBy(String::length)).joinToString()
    out += "; " + words.sortedWith(compareByDescending(::length)).joinToString()
    out += "; " + words.sortedBy(String::length).joinToString()
    out += "; " + words.sortedWith(compareBy(shift()::of)).joinToString()
    val boxed = listOf(Word("xy"), Word("z"), Word("aaa"))
    out += "; " + boxed.sortedWith(compareBy(Word::size)).joinToString { it.text }
    out += "; " + boxed.sortedWith(compareBy<Word>(Word::last).thenBy(Word::size)).joinToString { it.text }
    return reads == 1 && out == "a, bb, ccc; ccc, bb, a; a, bb, ccc; ccc, bb, a; z, xy, aaa; aaa, xy, z"
}
"#;
    let Some(classes) = lifted_methods_of(source, &["LiftedNamesKt"]) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in classes {
        assert!(!reference.is_empty(), "{class}: kotlinc lifted something");
        assert_eq!(ours, reference, "{class}");
    }
}

#[test]
fn backticked_names_lift_with_identifier_characters() {
    let source = "fun `my test-é9٢Ⅷ`(): Int {\n\
            \x20   val first = { 1 }\n\
            \x20   fun `my local٢Ⅷ`() = 2\n\
            \x20   return first() + `my local٢Ⅷ`()\n\
            }\n\
            class Spec {\n\
            \x20   fun `reads a value`(): Int {\n\
            \x20       val read = { 3 }\n\
            \x20       return read()\n\
            \x20   }\n\
            }\n";
    for class in ["BacktickedKt", "Spec"] {
        let compared = common::compare_with_kotlinc_plugin(
            "Backticked",
            source,
            class,
            &[common::stdlib_jar()],
            "1.8",
            &[],
        )
        .expect("reference kotlinc and javap must be available");
        assert!(
            compared.krusty_bytes == compared.reference_bytes,
            "{class} differs\n--- kotlinc ---\n{}\n--- krusty ---\n{}",
            compared.reference,
            compared.krusty
        );
    }
}

/// Local-function numbering keys on the raw Kotlin name, before sanitizing the emitted segment.
/// These distinct raw names therefore remain unnumbered even though both spell `my_local`, and
/// kotlinc reports the methods they lift to as a platform declaration clash at each declaration:
/// on a file facade, on a class, with a captured parameter or local, and after an annotation.
#[test]
fn sanitized_local_function_names_clash_like_kotlinc() {
    let source = "fun collision(): Int {\n\
            \x20   fun `my local`() = 1\n\
            \x20   fun `my-local`() = 2\n\
            \x20   return `my local`() + `my-local`()\n\
            }\n\
            class Spec {\n\
            \x20   fun member(): Int {\n\
            \x20       fun `a b`() = 1\n\
            \x20       fun `a-b`() = 2\n\
            \x20       return `a b`() + `a-b`()\n\
            \x20   }\n\
            }\n\
            fun captured(y: String): Int {\n\
            \x20   @Suppress(\"UNUSED\") fun `p q`(x: Int) = x + y.length\n\
            \x20   fun `p-q`(x: Int) = x - y.length\n\
            \x20   return `p q`(1) + `p-q`(2)\n\
            }\n\
            fun capturedLocal(): Int {\n\
            \x20   val v = 3\n\
            \x20   fun `r s`(x: Int) = x + v\n\
            \x20   fun `r-s`(x: Int) = x - v\n\
            \x20   return `r s`(1) + `r-s`(2)\n\
            }\n";
    let result = common::compiler_diagnostics(
        &[("SanitizedCollision.kt", source)],
        &[common::stdlib_jar()],
    );
    common::expect_identical_rejection(&result, "sanitized local-function clash");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        common::rendered_error_blocks(&result.reference_stderr, true)
    );
}

/// A lambda invoked where it is written is expanded in place and lifts nothing, so what it
/// contains takes the numbers of the declaration around it. The expanded implementation is no
/// method, so it cannot clash with the lifted method that shares its spelling.
#[test]
fn a_lambda_in_an_immediately_invoked_lambda_is_lifted_without_a_clash() {
    let Some(classes) = lifted_methods_of(
        include_str!("box_regressions/lambdaNestedInImmediateLambda.kt"),
        &["C"],
    ) else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    for (class, reference, ours) in classes {
        assert!(!reference.is_empty(), "{class}: kotlinc lifted something");
        assert_eq!(
            ours, reference,
            "{class}: lifted methods differ from kotlinc"
        );
    }
}

#[test]
fn a_lambda_in_an_immediately_invoked_lambda_runs() {
    let program = include_str!("box_regressions/lambdaNestedInImmediateLambda.kt");
    let jdk = common::jdk_modules();
    let output = common::compile_and_run_box(
        program,
        "ImmediateLambdas",
        &[common::stdlib_jar()],
        Some(jdk.as_path()),
    );
    assert_eq!(output.as_deref(), Some("OK"));
}

/// A lambda invoked where it is written is expanded there, so the getter of a delegated local it
/// declares takes the next number of the sequence around it, as if the lambda were never written.
#[test]
fn a_delegated_local_in_an_immediately_invoked_lambda_is_named_from_the_enclosing_sequence() {
    let src = "fun top(n: Int) = { val t by lazy { n }; t }()\n\
         fun nested(n: Int) = { { val t by lazy { n }; t }() }\n\
         fun local(n: Int): Int {\n\
         \x20   fun inner() = { val t by lazy { n }; t }()\n\
         \x20   return inner()\n\
         }\n";
    common::assert_classes_identical_to_kotlinc(
        "ImmediateLambdaDelegate",
        src,
        &["ImmediateLambdaDelegateKt"],
    );
}
