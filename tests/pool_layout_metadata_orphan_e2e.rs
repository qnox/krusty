//! Constant-pool relayout places orphans retained only by `@kotlin.Metadata` before
//! `SourceFile`'s value and trailing class attributes in ASM visit order.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn metadata_orphan_after_eliminated_value_class_assignment_matches_kotlinc() {
    assert_module_matches_kotlinc(&[(
        "MetadataOrphan.kt",
        "@JvmInline\n\
         value class InlineNullableRef(val a: Any?)\n\
         \n\
         fun test(d: InlineNullableRef) {\n\
         \x20   val d0 = d\n\
         \x20   val d1: Any = d\n\
         \x20   val d2: Any? = d\n\
         \x20   val d3: InlineNullableRef = d\n\
         \x20   val d4: InlineNullableRef? = d\n\
         }\n\
         \n\
         fun box(): String {\n\
         \x20   test(InlineNullableRef(\"other\"))\n\
         \x20   return \"OK\"\n\
         }\n",
    )]);
}
