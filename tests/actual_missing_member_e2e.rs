//! `ACTUAL_MISSING` on a class member or constructor property that answers an `expect` member without `actual`.

use super::no_expect_for_actual_e2e::{assert_named_identical, named_split_reports};

/// A function or property of an `actual` class that answers an `expect` member without writing
/// `actual` is named at its own name; the member that does write it stays silent.
#[test]
fn a_member_that_answers_an_expect_member_without_actual_is_named_actual_missing() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingMember",
            &[(
                "common.kt",
                "expect class Foo {\n    fun bar(): String\n    val baz: Int\n    fun qux(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Foo {\n    fun bar(): String = \"bar\"\n    val baz: Int = 1\n    actual fun qux(): Int = 2\n}\n",
            )],
        ),
        &["ACTUAL_MISSING", "ACTUAL_MISSING"],
    );
}

/// A constructor property that writes `actual` answers its expect member, and a body property that
/// answers none is the class's own: neither is named, and an unmarked constructor property is named
/// at its own name rather than at the first body property.
#[test]
fn a_constructor_property_is_marked_and_named_by_its_own_declaration() {
    let (reference, krusty) = named_split_reports(
        "NamedActualConstructorProperty",
        &[(
            "common.kt",
            "interface Base { val capacity: Int }\nexpect abstract class Derived(capacity: Int) : Base {\n    final override val capacity: Int\n}\n",
        )],
        &[(
            "platform.kt",
            "actual abstract class Derived\nactual constructor(actual final override val capacity: Int) : Base {\n    private val instances = arrayOfNulls<Any?>(capacity)\n}\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "a marked constructor property is accepted"
    );
}

#[test]
fn an_unmarked_constructor_property_is_named_actual_missing_at_its_name() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingConstructorProperty",
            &[(
                "common.kt",
                "interface Base { val capacity: Int }\nexpect abstract class Derived(capacity: Int) : Base {\n    final override val capacity: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual abstract class Derived\nactual constructor(final override val capacity: Int) : Base {\n    private val instances = arrayOfNulls<Any?>(capacity)\n}\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}

/// A value class's parameter property answers the expect's without `actual`, while another
/// unmarked member of the same class still is named.
#[test]
fn a_value_class_parameter_property_needs_no_actual_but_its_other_members_do() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingValueClass",
            &[(
                "common.kt",
                "@kotlin.jvm.JvmInline\nexpect value class V(val s: String) { fun foo(): Int }\n",
            )],
            &[(
                "platform.kt",
                "@kotlin.jvm.JvmInline\nactual value class V(val s: String) { fun foo(): Int = 1 }\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}

#[test]
fn an_inline_class_parameter_property_needs_no_actual_but_its_other_members_do() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingInlineClass",
            &[(
                "common.kt",
                "expect inline class I(val x: Int) { fun foo(): Int }\n",
            )],
            &[(
                "platform.kt",
                "actual inline class I(val x: Int) { fun foo(): Int = x }\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}
