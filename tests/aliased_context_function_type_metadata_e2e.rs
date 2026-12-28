//! kotlinc interns the annotations a context function type carries in `@Metadata` before the name of
//! the type alias that abbreviates it, which orders the string table of every class that writes one.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/aliasedContextFunctionTypes.kt");

#[test]
fn aliased_context_function_types_match_complete_kotlin_artifacts() {
    let classes =
        common::classes_against_kotlinc_module(&[("aliasedContextFunctionTypes.kt", PROGRAM)]);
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
