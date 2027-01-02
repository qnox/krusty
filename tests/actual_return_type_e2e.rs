//! `EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE`: an actual whose explicit result type differs from its expect.

use super::no_expect_for_actual_e2e::{
    assert_named_identical, named_fragment_reports, named_split_reports,
};

#[test]
fn an_actual_function_with_another_result_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleFunctionResult",
            &[("common.kt", "expect fun answer(): Int\n")],
            &[("platform.kt", "actual fun answer(): String = \"\"\n")],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE"],
    );
}

#[test]
fn an_actual_property_with_another_type_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatiblePropertyResult",
            &[("common.kt", "expect val answer: Int\n")],
            &[("platform.kt", "actual val answer: String = \"\"\n")],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE"],
    );
}

#[test]
fn an_actual_member_with_another_result_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleMemberResult",
            &[(
                "common.kt",
                "expect class Box {\n    fun get(): Int\n    val size: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Box {\n    actual fun get(): String = \"\"\n    actual val size: String = \"\"\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

/// A result that is only a subtype, only nullable, or only differently parameterized is not the
/// expect's result either: the reference compiler compares the two types for equality.
#[test]
fn a_narrower_nullable_or_reparameterized_result_is_incompatible() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleResultShapes",
            &[(
                "common.kt",
                "expect fun narrower(): Any\nexpect fun nullable(): Int?\nexpect fun arguments(): List<Any>\n",
            )],
            &[(
                "platform.kt",
                "actual fun narrower(): String = \"\"\nactual fun nullable(): Int = 1\nactual fun arguments(): List<String> = emptyList()\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

#[test]
fn an_actual_that_writes_its_expects_result_type_is_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedCompatibleResults",
        &[(
            "common.kt",
            "expect fun <T> same(t: T): T\nexpect val size: Int\nexpect class Box {\n    fun get(): List<String>?\n}\n",
        )],
        &[(
            "platform.kt",
            "actual fun <T> same(t: T): T = t\nactual val size: Int = 1\nactual class Box {\n    actual fun get(): List<String>? = null\n}\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "an equal result is no incompatibility"
    );
}

#[test]
fn an_actual_subclass_override_with_a_narrower_return_type_against_expect_superclass_is_incompatible(
) {
    assert_named_identical(
        named_fragment_reports(
            "NamedInheritedFlexibleReturnType",
            "expect open class Base {\n    open fun foo(): MutableList<String>\n}\nexpect open class Foo : Base\n",
            "actual typealias Base = BaseJava\nactual open class Foo : Base() {\n    override fun foo(): List<String> = super.foo()\n}\n",
            &[(
                "BaseJava.java",
                "import java.util.List;\npublic class BaseJava {\n    public List<String> foo() {\n        return null;\n    }\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE"],
    );
}

#[test]
fn an_actual_subclass_override_with_a_narrower_return_type_against_open_superclass_is_incompatible()
{
    assert_named_identical(
        named_fragment_reports(
            "NamedInheritedOpenReturnType",
            "open class Base {\n    open val value: Any = \"\"\n    open fun foo(): Any = \"\"\n}\nexpect open class Foo : Base\n",
            "actual open class Foo : Base() {\n    override val value: String = \"\"\n    override fun foo(): String = \"\"\n}\n",
            &[],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

#[test]
fn an_actual_subclass_override_with_the_same_return_type_as_its_expect_superclass_is_accepted() {
    let (reference, krusty) = named_fragment_reports(
        "NamedInheritedCompatibleReturnType",
        "expect open class Base {\n    open fun foo(): MutableList<String>\n}\nexpect open class Foo : Base\n",
        "actual open class Base {\n    actual open fun foo(): MutableList<String> = mutableListOf()\n}\nactual open class Foo : Base() {\n    override fun foo(): MutableList<String> = super.foo()\n}\n",
        &[],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "an equal inherited return type is no incompatibility"
    );
}
