//! A source `vararg` parameter overrides a vararg parameter that a compiled dependency declares.
//! Kotlin metadata spells the dependency's array `Array<out T>`, a source parameter is the plain
//! packed `Array<T>`, and kotlinc matches them. The dependency is built by the reference kotlinc,
//! as a real dependency jar's class files are; the whole library and consumer programs live in the
//! shared portable inventory.

use super::common;

#[test]
fn a_source_vararg_overrides_a_dependency_vararg() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/dependencyVarargOverriddenFromSource.kt"
    ))
    .expect("the fixture has a library and a main module");
    let [library, main] = modules.as_slice() else {
        panic!("expected the library and main modules");
    };
    let (_, library_source) = &library.files[0];
    let (_, main_source) = &main.files[0];
    let library_classes = common::kotlinc_lib_out(&[("Lib.kt", library_source)])
        .expect("reference kotlinc builds the dependency");
    assert_eq!(
        common::kotlinc_box_result_with_classpath(
            main_source,
            std::slice::from_ref(&library_classes)
        ),
        "OK",
        "kotlinc's own result"
    );
    assert_eq!(
        common::expect_box_run_against_kotlinc(library_source, main_source)
            .expect("the reference compiler builds the dependency"),
        "OK",
        "krusty's result against the same dependency"
    );
}
