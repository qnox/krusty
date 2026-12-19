//! A value class's generated `equals-impl(U, Object)` and `hashCode-impl(U)` treat the sole
//! property exactly as a data class treats one of its properties, as kotlinc's generator does.
//!
//! The hash is the declared type's own: `String.hashCode()`, a wrapper's static `hashCode`,
//! `Arrays.hashCode` (its `Object[]` overload for any reference array), a nested value class's `hashCode-impl`. A type that admits null (`String?`,
//! `Int?`, `IntArray?`, an unbounded `T`) hashes behind `v == null ? 0 : …`, never through
//! `Objects.hashCode`, and a nullable primitive is never unboxed for it. Equality unboxes the other
//! value into a temporary first and compares `arg0` with it through the declared type's equality,
//! so a reference temporary stays on the stack (`aload_0; swap`). A nested value class is called
//! with its own carrier, which stops at a nullable value class the JVM keeps boxed (`Count?`).

use super::common;

const SRC: &str = include_str!("box_regressions/valueClassEqualityAndHashesRun.kt");

/// `class`'s `member` instructions, call targets included, match kotlinc's.
fn assert_same_instructions(class: &str, member: &str) {
    let built = common::compare_with_kotlinc_plugin(
        "ValueClassEqualsHash",
        &common::portable_sources::for_jvm(SRC),
        class,
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc emits {class}.{member}");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference,
        "{class}.{member}"
    );
}

const CLASSES: [(&str, &str); 15] = [
    ("Label", "java.lang.String"),
    ("MaybeLabel", "java.lang.String"),
    ("MaybeCount", "java.lang.Integer"),
    ("Anything", "java.lang.Object"),
    ("Slot", "java.lang.Object"),
    ("Present", "Owned"),
    ("Chained", "Owned"),
    ("Cells", "int[]"),
    ("MaybeCells", "int[]"),
    ("Wrapped", "java.lang.String"),
    ("Count", "int"),
    ("OwnedValues", "OwnedId[]"),
    ("OwnedRefs", "Owned[]"),
    ("MaybeCountBox", "Count"),
    ("NestedBox", "Count"),
];

#[test]
fn hash_code_impl_hashes_the_declared_type_like_kotlinc() {
    for (class, carrier) in CLASSES {
        assert_same_instructions(class, &format!("static int hashCode-impl({carrier});"));
    }
}

#[test]
fn equals_impl_compares_through_a_temporary_like_kotlinc() {
    for (class, carrier) in CLASSES {
        assert_same_instructions(
            class,
            &format!("static boolean equals-impl({carrier}, java.lang.Object);"),
        );
    }
}

/// The generator is shared: a data class's nullable array property also hashes by content,
/// `Arrays.hashCode` behind the null check, not the array's identity `hashCode()`, and a reference
/// array of a value class takes the `Object[]` overload.
#[test]
fn a_data_class_hashes_a_nullable_array_by_content() {
    let src = "data class Bag(val cells: IntArray?, val name: String?, val tags: Array<UInt>)\n";
    let built = common::compare_with_kotlinc_plugin(
        "DataClassNullableArrayHash",
        src,
        "Bag",
        &[common::stdlib_jar()],
        "25",
        &[],
    )
    .expect("reference kotlinc is provisioned");
    let member = "public int hashCode();";
    let reference = common::method_instructions(&built.reference, member);
    assert!(!reference.is_empty(), "kotlinc emits Bag.hashCode");
    assert_eq!(
        common::method_instructions(&built.krusty, member),
        reference
    );
}
