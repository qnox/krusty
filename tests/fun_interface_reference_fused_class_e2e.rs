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
