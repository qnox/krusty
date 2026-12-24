//! A Java source compiled beside Kotlin names a Kotlin classifier directly. kotlinc accepts the
//! call; the parameter type is that classifier, not an unresolved name.

use super::common;

#[test]
fn a_java_constructor_parameter_is_the_same_module_kotlin_classifier() {
    let sources = [
        ("app/Item.kt", "package app\ninterface Item\n"),
        (
            "app/Box.java",
            "package app;\npublic class Box {\n    public Box(Item item) {}\n    public Item item() { return null; }\n}\n",
        ),
        (
            "app/Use.kt",
            "package app\nfun use(item: Item): Item = Box(item).item()\n",
        ),
    ];
    let result = common::compiler_diagnostics(&sources, &[common::stdlib_jar()]);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "krusty stderr:\n{}\nstdout:\n{}",
        result.krusty_stderr, result.krusty_stdout
    );
}
