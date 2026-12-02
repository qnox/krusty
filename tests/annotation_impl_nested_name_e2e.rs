//! An instantiated annotation's `toString` names its class by the Kotlin qualified name
//! (`@Outer.Inner(v=1)`), where the JVM name joins nested classes with `$`.

use super::common;

const NESTED: &str = r#"
class Outer { annotation class Inner(val v: Int) }
annotation class Plain
fun box(): String {
    if (Outer.Inner(1).toString() != "@Outer.Inner(v=1)") return Outer.Inner(1).toString()
    if (Plain().toString() != "@Plain()") return Plain().toString()
    return "OK"
}
"#;

#[test]
fn a_nested_annotation_instance_renders_its_kotlin_qualified_name() {
    let classes = common::classes_against_kotlinc_module(&[("NestedAnnotationName.kt", NESTED)]);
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
