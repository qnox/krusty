//! The classifiers a local class declares as members: the classes their bodies declare are named
//! under them, and a `companion object` among them is rejected as kotlinc rejects it.

use super::common;

// PLATFORM-SPECIFIC: compare every JVM class of the shared program with kotlinc's.
#[test]
fn classes_declared_inside_a_local_classs_member_classes_are_kotlincs() {
    let source = include_str!("box_regressions/LocalClassMemberClassifiers.kt");
    for class in [
        "LocalClassMemberClassifiersKt",
        "LocalClassMemberClassifiersKt$box$Outer",
        "LocalClassMemberClassifiersKt$box$Outer$Inner",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$held$1",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper$value$Local",
        "LocalClassMemberClassifiersKt$box$Outer$Inner$Deeper$value$Local$value$1",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1$Member",
        "LocalClassMemberClassifiersKt$box$Outer$anonymous$wrapper$1$Member$value$1",
    ] {
        common::assert_class_matches_kotlinc("LocalClassMemberClassifiers", source, class);
    }
    common::expect_box_same_as_kotlinc(source, "LocalClassMemberClassifiersRun");
}

#[test]
fn a_companion_object_in_a_local_class_is_rejected_for_its_modifier_alone() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Companions.kt",
        r#"fun bare(): Any {
    class A { companion object }
    return A()
}
fun named(): Any {
    class B {
        companion object Named {
            fun value() = object {}
        }
    }
    return B.value()
}
"#,
    )]);
}
