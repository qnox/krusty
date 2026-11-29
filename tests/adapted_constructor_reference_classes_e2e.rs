//! A constructor reference adapted for a default or a vararg argument is an
//! `AdaptedFunctionReference` class in kotlinc, named after its position in the file, like any
//! other constructor reference.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/adaptedConstructorReferenceClasses.kt");
const STEM: &str = "AdaptedConstructorReferenceClasses";

#[test]
fn adapted_constructor_references_are_classes() {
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
            "AdaptedConstructorReferenceClassesKt",
            "AdaptedConstructorReferenceClassesKt$box$inner$1",
            "AdaptedConstructorReferenceClassesKt$box$withDefault$1",
            "AdaptedConstructorReferenceClassesKt$box$withVararg$1",
            "Foo",
            "Foo$Bar",
            "WithDefault",
            "WithVararg",
        ]
    );
    for class in names.iter().filter(|class| class.contains("$box$")) {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn adapted_constructor_references_compare_by_their_adaptation() {
    let program = include_str!("box_regressions/adaptedConstructorReferenceEquality.kt");
    assert_eq!(
        common::expect_box_run_with_stdlib(program, "AdaptedConstructorReferenceEquality"),
        "OK"
    );
}
