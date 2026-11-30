//! A callable reference converted to a Kotlin fun interface is one class in kotlinc: it implements
//! the interface and `FunctionAdapter`, its method calls the target directly, and its delegate is
//! a `FunctionReferenceImpl` built in `getFunctionDelegate`, with no reference class of its own.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/funInterfaceReferenceFusedClass.kt");
const STEM: &str = "FunInterfaceReferenceFusedClass";

#[test]
fn a_fun_interface_reference_is_one_class() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    let classes = common::compile_in_process_metadata_cp_module_target(
        PROGRAM,
        STEM,
        &[common::stdlib_jar()],
        "main",
        None,
    )
    .expect("the program compiles");
    let mut names = classes
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "Combine",
            "FunInterfaceReferenceFusedClassKt",
            "FunInterfaceReferenceFusedClassKt$combine$1",
        ]
    );
    for class in names.iter().filter(|class| class.contains('$')) {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

// PLATFORM-SPECIFIC: reference equality of two fun interface conversions is the JVM's
// `FunctionAdapter` contract, which the fused class implements through its delegate.
const EQUALITY: &str = r#"
fun interface Combine {
    fun accept(i: Int, s: String): String
}

fun repeatText(count: Int, text: String): String = text.repeat(count)
fun other(count: Int, text: String): String = text

fun box(): String {
    if (Combine(::repeatText) != Combine(::repeatText)) return "fail: equal references differ"
    if (Combine(::repeatText) == Combine(::other)) return "fail: different references equal"
    return "OK"
}
"#;

#[test]
fn fused_fun_interface_references_compare_by_their_delegate() {
    assert_eq!(
        common::expect_box_run_with_stdlib(EQUALITY, "FunInterfaceReferenceEquality"),
        "OK"
    );
}

// A conversion written in an inline function is not fused: that class is the inline function's,
// regenerated at its call sites, which the JVM does not yet write like kotlinc.
const INLINE_PROGRAM: &str = r#"
fun interface Combine {
    fun accept(i: Int, s: String): String
}

fun repeatText(count: Int, text: String): String = text.repeat(count)

inline fun make() = Combine(::repeatText)

fun box(): String {
    val combine = make()
    if (combine.accept(2, "O") != "OO") return "fail: ${combine.accept(2, "O")}"
    return "OK"
}
"#;

#[test]
fn a_fun_interface_reference_in_an_inline_function_compiles() {
    assert_eq!(
        common::expect_box_run_with_stdlib(INLINE_PROGRAM, "FunInterfaceReferenceInInlineFunction"),
        "OK"
    );
}

const ADAPTED_PROGRAM: &str =
    include_str!("box_regressions/funInterfaceAdaptedReferenceEquality.kt");
const ADAPTED_STEM: &str = "FunInterfaceAdaptedReferenceEquality";

#[test]
fn an_adapted_fun_interface_reference_delegates_to_an_adapted_reference() {
    assert_eq!(
        common::expect_box_run_with_stdlib(ADAPTED_PROGRAM, ADAPTED_STEM),
        "OK"
    );
    let classes = common::compile_in_process_metadata_cp_module_target(
        ADAPTED_PROGRAM,
        ADAPTED_STEM,
        &[common::stdlib_jar()],
        "main",
        None,
    )
    .expect("the program compiles");
    let fused = classes
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| name.contains('$'))
        .collect::<Vec<_>>();
    assert_eq!(
        fused,
        ["FunInterfaceAdaptedReferenceEqualityKt$box$greet$1"]
    );
    common::byte_diff_against_kotlinc_cp(
        ADAPTED_STEM,
        ADAPTED_PROGRAM,
        fused[0],
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("{} differs from kotlinc: {diff}", fused[0]));
}
