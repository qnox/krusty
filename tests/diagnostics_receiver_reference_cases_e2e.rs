//! Exact receiver, operator, and callable-reference diagnostic cases against kotlinc.

use super::diagnostics_parity_support::assert_error_parity;

#[test]
fn receiver_operator_and_callable_reference_errors_match_kotlinc_exactly() {
    let cases = [
        "fun f(x: String): Int = x.missing",
        "fun f(x: String): Int = x.`missing name`",
        "fun f(x: String?): Int? = x?.`missing name`",
        "fun f(x: String): Int = x.missing()",
        "class C { fun member(value: Int): Int = value }\nfun f(value: C?): Int = value.member(1)",
        "fun f(value: String?): String = value.substring(1)",
        "fun f(value: String?): String = value. /* gap */ substring(1)",
        "fun String.nonNullExtension(): Int = length\nfun f(value: String?): Int = value.nonNullExtension()",
        "class C(val block: () -> Int)\nfun f(value: C?): Int = value.block()",
        "fun <T : Any> T.nonNullGeneric(): Int = 1\nfun f(value: String?): Int = value.nonNullGeneric()",
        "class GenericHolder<T> { fun read(): Int = 1 }\nfun f(value: GenericHolder<String>?): Int = value.read()",
        "fun f(block: (() -> Int)?): Int = block.invoke()",
        "fun f(value: Any?): Boolean = value.equals(null)",
        "fun f(x: String): String = x.substring(\"no\")",
        "fun f(x: Int): Int = x.substring(1)",
        "fun f(): Int { if (1) return 1; return 0 }",
        "fun f(): Int = when { 1 -> 1; else -> 0 }",
        "class C\ncontext(c: C) fun f(x: Int): Int = x\nfun g(c: C): Int = with(c) { f() }",
        "class C\ncontext(c: C) fun f(x: Int): Int = x\nfun g(c: C): Int = with(c) { f(1, 2) }",
        "class C { fun unaryMinus(): C = this }\nfun g(): C = -C()",
        "class C { fun inc(): C = this }\nfun g(c: C) { var value = c; value++ }",
        "class C { fun plus(other: C): C = this }\nfun g(left: C, right: C): C = left + right",
        "class Parser\nfun Parser.decode(source: String): String = source\nfun Parser.decode(value: Int): String = value.toString()\nfun bad() { val parser = Parser(); val reference = parser::decode }",
        "fun cross(x: String, y: Any): String = \"A\"\nfun cross(x: CharSequence, y: CharSequence): String = \"B\"\nfun bad() { val reference: (String, String) -> String = ::cross }",
        "fun <T> applySame(block: (T) -> T, value: T): T = block(value)\nfun mismatched(x: String, suffix: Char = 'K'): Int = x.length + suffix.code\nfun bad(): Any = applySame(::mismatched, \"O\")",
        "fun foo(x: String, y: Char = 'K'): String = x + y\nfun <T, U> hold(f: (T) -> U): U = hold(f)\nfun bad(): String = hold<Int, String>(::foo)",
        "fun foo(x: Int, y: Char = 'K'): String = x.toString() + y\nfun <T : CharSequence, U> hold(f: (T) -> U): U = hold(f)\nfun bad(): String = hold(::foo)",
    ];
    assert_error_parity(&cases);
}

#[test]
fn projected_receivers_reject_inapplicable_extension_properties() {
    use super::{common, diagnostics_parity_support::complete_errors};

    let source = r#"package p

class Box<T>
class Other

val Box<String>.only: Int get() = 0
val Box<String>.shared: Int get() = 0
val Other.shared: Int get() = 0
var Box<String>.mutable: Int
    get() = 0
    set(value) {}

fun probe(box: Box<*>) {
    box.only
    box.shared
    box.mutable
    box.missing
}
"#;
    let diagnostics =
        common::compiler_diagnostics(&[("ProjectedErrors.kt", source)], &[common::stdlib_jar()]);
    assert_ne!(
        diagnostics.reference_code, 0,
        "projected accesses must be rejected"
    );
    assert_eq!(diagnostics.krusty_code, diagnostics.reference_code);
    let reference = complete_errors(&diagnostics.reference_stderr, true);
    assert_eq!(reference.len(), 4, "{reference:#?}");
    assert_eq!(complete_errors(&diagnostics.krusty_stderr, true), reference);
}

#[test]
fn an_empty_upper_bound_intersection_keeps_the_callable_reference_adapter() {
    use super::common;
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    // The rejection on the older compiler is checked by the diagnostic cases above.
    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }

    let work = common::scratch_dir().expect("allocate callable reference fixture");
    let source = work.join("Hold.kt");
    std::fs::write(
        &source,
        "fun foo(x: Int, y: Char = 'K'): String = x.toString() + y\n\
         fun <T : CharSequence, U> hold(f: (T) -> U): U = hold(f)\n\
         fun bad(): String = hold(::foo)\n",
    )
    .expect("write callable reference fixture");
    let source = source.to_str().expect("UTF-8 source path");
    let reference = work.join("reference");
    let krusty = work.join("krusty");
    let flag = "-Xrender-internal-diagnostic-names";
    let args = [
        "-d",
        reference.to_str().expect("UTF-8 reference output path"),
        flag,
        source,
    ];
    let (exit, stderr) =
        common::kotlinc_compile(&args.map(str::to_owned)).expect("reference compiler available");
    assert_eq!(exit, 0, "{stderr}");
    assert!(
        stderr.contains(
            "Hold.kt:3:21: warning: [INFERRED_TYPE_VARIABLE_INTO_POSSIBLE_EMPTY_INTERSECTION]"
        ),
        "{stderr}"
    );

    let mut args = args;
    args[1] = krusty.to_str().expect("UTF-8 krusty output path");
    let output = std::process::Command::new(common::krusty_binary())
        .args(args)
        .output()
        .expect("run krusty CLI");
    common::assert_same_cli_diagnostic_stream(&output, exit, &stderr, &work, &args);
    for class in ["HoldKt.class", "HoldKt$bad$1.class"] {
        assert!(
            std::fs::read(krusty.join(class)).expect("krusty class emitted")
                == std::fs::read(reference.join(class)).expect("reference class emitted"),
            "{class} differs from kotlinc"
        );
    }
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn an_applicable_extension_beats_a_member_with_an_empty_inferred_intersection() {
    use super::common;

    let source = include_str!("box_regressions/RankedIntersection.kt");
    let diagnostics = common::compiler_diagnostics(
        &[("RankedIntersection.kt", source)],
        &[common::stdlib_jar()],
    );
    assert_eq!(
        diagnostics.reference_code, 0,
        "{}",
        diagnostics.reference_stderr
    );
    assert_eq!(diagnostics.krusty_code, 0, "{}", diagnostics.krusty_stderr);
    assert!(
        diagnostics.reference_stderr.is_empty(),
        "{}",
        diagnostics.reference_stderr
    );
    assert!(
        diagnostics.krusty_stderr.is_empty(),
        "{}",
        diagnostics.krusty_stderr
    );
    common::expect_box_same_as_kotlinc(source, "RankedIntersection");
}

#[test]
fn super_member_access_from_public_inline_function_matches_kotlinc_exactly() {
    let cases = [
        "open class Base { fun member(): String = \"B\" }\nclass C : Base() {\n    inline fun f(): String = super.member()\n}",
        "interface I { fun member(): String = \"I\" }\nclass C : I {\n    @PublishedApi internal inline fun f(): String = super<I>.member()\n}",
        "open class Base { fun member(): String = \"B\" }\nclass C : Base() {\n    inline fun f(): String = { super.member() }()\n}",
        "open class Base { fun member(): String = \"B\" }\nclass C : Base() {\n    inline fun f(): Any = object { fun run() = super@C.member() }.run()\n}",
        "open class Base { fun member(): String = \"B\" }\nenum class E { A, B { inline fun inside(): String = super.name }; }\nclass C : Base() {\n    inline fun f(): Any = object : Base() { inline fun own(): String = super.member() }\n    inline fun g(): String = super.member()\n}",
        "open class Base { fun member(): String = \"B\" }\nclass Outer : Base() {\n    inner class Inner : Base() {\n        inline fun f(): String = super@Outer.member() + super.member()\n    }\n}",
    ];
    assert_error_parity(&cases);
}

#[test]
fn contravariant_receiver_empty_intersection_loses_to_more_general_overload() {
    use super::common;
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    // Empty-intersection candidate deprioritization (`FixApplicabilityOfEmptyIntersection`) is a 2.5.0 feature.
    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }

    let source = "\
interface A<T>\n\
interface B<T> : A<T>\n\
fun <T : Comparable<T>, S : T?> B<in S>.foo(t: T) = 1\n\
fun <T : Comparable<T>, S : T?> A<in S>.foo(other: A<in S>) = 2\n\
interface C<T> : B<T>, Comparable<C<*>>\n\
fun test(x: C<Long?>): Int = x.foo(x)\n\
fun box(): String {\n\
    val value = object : C<Long?> {\n\
        override fun compareTo(other: C<*>): Int = 0\n\
    }\n\
    return if (test(value) == 2) \"OK\" else \"FAIL\"\n\
}\n";
    let diagnostics = common::compiler_diagnostics_with_shared_args(
        &[("Kt51016.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    assert_eq!(
        diagnostics.reference_code, 0,
        "{}",
        diagnostics.reference_stderr
    );
    assert_eq!(diagnostics.krusty_code, 0, "{}", diagnostics.krusty_stderr);
    assert!(
        diagnostics.reference_stderr.is_empty(),
        "{}",
        diagnostics.reference_stderr
    );
    diagnostics.assert_identical_stderr("Kt51016.kt");
    common::expect_box_same_as_kotlinc(source, "Kt51016");
}

#[test]
fn single_contravariant_receiver_empty_intersection_matches_kotlinc_diagnostics() {
    use super::common;
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }

    let source = "\
interface A<T>\n\
interface B<T> : A<T>\n\
fun <T : Comparable<T>, S : T?> B<in S>.foo(t: T) = 1\n\
interface C<T> : B<T>, Comparable<C<*>>\n\
fun test(x: C<Long?>): Int = x.foo(x)\n";
    let diagnostics = common::compiler_diagnostics_with_shared_args(
        &[("Kt51016Single.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    assert_eq!(
        diagnostics.reference_code, 0,
        "{}",
        diagnostics.reference_stderr
    );
    assert_eq!(diagnostics.krusty_code, 0, "{}", diagnostics.krusty_stderr);
    assert_eq!(common::compiler_errors(&diagnostics.reference_stderr), []);
    assert_eq!(common::compiler_errors(&diagnostics.krusty_stderr), []);

    let warning_headers = |stderr: &str| -> Vec<(String, usize, usize, String, String)> {
        stderr
            .lines()
            .filter_map(|line| {
                let (location, rest) = line.split_once(": warning: ")?;
                let mut fields = location.rsplitn(3, ':');
                let column = fields.next()?.trim().parse().ok()?;
                let line_no = fields.next()?.trim().parse().ok()?;
                let path = fields.next()?.trim();
                let file = std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_string();
                let rest = rest.strip_prefix('[')?;
                let (factory, message) = rest.split_once("] ")?;
                Some((
                    file,
                    line_no,
                    column,
                    factory.to_string(),
                    message.trim().to_string(),
                ))
            })
            .collect()
    };

    let reference = warning_headers(&diagnostics.reference_stderr);
    let krusty = warning_headers(&diagnostics.krusty_stderr);
    assert_eq!(
        reference,
        vec![(
            "Kt51016Single.kt".to_string(),
            5,
            32,
            "INFERRED_TYPE_VARIABLE_INTO_POSSIBLE_EMPTY_INTERSECTION".to_string(),
            "Type argument for type parameter 'S' has possible incompatible upper bounds: Long?, C<Long?>? (final class and interface: kotlin/Long, C<kotlin/Long?>).".to_string(),
        )]
    );
    assert_eq!(
        krusty,
        vec![(
            "Kt51016Single.kt".to_string(),
            5,
            32,
            "INFERRED_TYPE_VARIABLE_INTO_POSSIBLE_EMPTY_INTERSECTION".to_string(),
            "Type argument for type parameter 'S' has possible incompatible upper bounds: C<Long?>, Long (final class and interface).".to_string(),
        )]
    );
}
