//! A constructor reference used as a `Unit` function value discards the constructed instance,
//! which kotlinc reports as a result conversion: the reference is an `AdaptedFunctionReference`
//! whose reflected signature is still the constructor's `<init>` descriptor.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/constructorReferenceToUnit.kt");
const STEM: &str = "ConstructorReferenceToUnit";

#[test]
fn constructor_reference_to_unit_is_an_adapted_reference_class() {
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
            "ConstructorReferenceToUnitKt",
            "ConstructorReferenceToUnitKt$box$1",
            "ConstructorReferenceToUnitKt$box$2",
            "ConstructorReferenceToUnitKt$box$3",
            "Outer",
            "Outer$Inner",
            "Plain",
            "WithDefault",
        ]
    );
    for class in names.iter().filter(|class| class.contains("$box$")) {
        common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()])
            .expect("reference kotlinc is provisioned")
            .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
