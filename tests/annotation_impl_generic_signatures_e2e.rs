//! A generic annotation's implementation class, and the accessors of an annotation interface, carry
//! the generic `Signature`s kotlinc writes: the implemented interface applied to its own
//! parameters, the constructor's and fields' type arguments, and every declaration-site wildcard on
//! an annotation member's result.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/genericAnnotationInstances.kt");
const ACROSS_MODULES: &str =
    include_str!("box_regressions/multimodule/genericAnnotationInstancesAcrossModules.kt");

fn assert_identical(classes: common::ClassSets) {
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>(),
        "the complete emitted class inventory must match"
    );
    let differences = classes
        .reference
        .iter()
        .filter_map(|(name, reference)| {
            let ours = &classes.krusty[name];
            (reference != ours).then(|| common::exact_class_difference(name, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn generic_annotation_classes_match_kotlinc() {
    assert_identical(common::classes_against_kotlinc_module(&[(
        "genericAnnotationInstances.kt",
        PROGRAM,
    )]));
}

#[test]
fn implementations_of_a_dependencys_generic_annotations_match_kotlinc() {
    let (library, main) = ACROSS_MODULES
        .split_once("// MODULE: main(lib)")
        .expect("the program has a library module and a main module");
    let classpath = common::kotlinc_library(library).expect("kotlinc builds the library");
    assert_identical(common::classes_against_kotlinc_module_cp(
        &[("main.kt", main)],
        &[classpath],
    ));
}
