use super::common::{
    self, assert_classes_identical_to_kotlinc, assert_classes_identical_to_kotlinc_against_jdk,
    assert_classes_identical_to_kotlinc_jdk,
};

#[test]
fn destructuring_component_binding_types_match_kotlinc_byte_for_byte_and_run() {
    let source = include_str!("box_regressions/destructuringComponentBindingTypes.kt");
    assert_eq!(
        common::expect_box_run_with_stdlib(source, "destructuringComponentBindingTypes"),
        "OK"
    );
    assert_classes_identical_to_kotlinc_jdk(
        "destructuringComponentBindingTypes",
        source,
        &[
            "DestructuredPair",
            "DestructuringComponentBindingTypesKt",
            "DestructuringComponentBindingTypesKt$checkValCapturesAndOverloads$LocalReader",
        ],
    );
}

#[test]
fn value_class_destructuring_keeps_unboxed_component_binding_type_and_matches_kotlinc() {
    let source = common::portable_sources::for_jvm(include_str!(
        "box_regressions/destructuringValueClassComponentBindingTypes.kt"
    ));
    assert_eq!(
        common::expect_box_run_with_stdlib(&source, "ValueClassDestructure"),
        "OK"
    );
    assert_classes_identical_to_kotlinc(
        "ValueClassDestructure",
        &source,
        &["Z", "ZPair", "ValueClassDestructureKt"],
    );
}

#[test]
fn name_based_destructuring_keeps_explicit_type_annotation_and_matches_kotlinc() {
    let source = include_str!("box_regressions/destructuringNameBasedComponentBindingTypes.kt");
    assert_eq!(
        common::expect_box_run_with_stdlib(source, "NameBasedDestructureTypes"),
        "OK"
    );
    assert_classes_identical_to_kotlinc_jdk(
        "NameBasedDestructureTypes",
        source,
        &["NameBasedDestructureTypesKt"],
    );
}

#[test]
fn java_platform_component_destructuring_matches_kotlinc() {
    let Some((classes_dir, _)) = common::javac_compile(
        &[(
            "JDestructureBox.java".to_string(),
            r#"
public class JDestructureBox {
    public String component1() { return "hi"; }
    public Integer component2() { return 42; }
}
"#
            .to_string(),
        )],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = r#"
fun check(j: JDestructureBox): String {
    val (s: String?, i: Int?) = j
    return "$s:$i"
}

fun box(): String {
    val r = check(JDestructureBox())
    return if (r == "hi:42") "OK" else r
}
"#;
    assert_classes_identical_to_kotlinc_against_jdk(
        "JavaPlatformDestructure",
        source,
        &["JavaPlatformDestructureKt"],
        std::slice::from_ref(&classes_dir),
    );
    if let Some(root) = classes_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}
