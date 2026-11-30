//! An array classifier's constructor used as a function value (`::Array`, `::IntArray`) is a
//! `FunctionReferenceImpl` class in kotlinc, named after its position in the file. It reflects the
//! array class's `<init>` and builds the array in its own `invoke`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/arrayConstructorReferenceClasses.kt");
const STEM: &str = "ArrayConstructorReferenceClasses";

#[test]
fn array_constructor_references_are_classes() {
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
            "ArrayConstructorReferenceClassesKt",
            "ArrayConstructorReferenceClassesKt$box$doubled$1",
            "ArrayConstructorReferenceClassesKt$box$ints$1",
            "ArrayConstructorReferenceClassesKt$box$strings$1",
        ]
    );
    for class in names.iter().filter(|class| class.contains("$box$")) {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

const OVERLOADS: &str =
    include_str!("box_regressions/arrayConstructorReferenceOverloadEquality.kt");

#[test]
fn array_constructor_reference_overloads_have_distinct_identities() {
    common::expect_box_ok_with_stdlib(OVERLOADS, "ArrayConstructorReferenceOverloadEquality");
    common::expect_native_box(OVERLOADS, "ArrayConstructorReferenceOverloadEquality", "OK");
}
