//! `EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY`: an actual that is visible otherwise than its expect.

use super::no_expect_for_actual_e2e::{assert_named_identical, named_split_reports};

#[test]
fn an_actual_function_less_visible_than_its_expect_is_named_incompatible_visibility() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityFunction",
            &[(
                "common.kt",
                "expect fun open(): Int\ninternal expect fun hidden(): Int\nexpect fun closed(): Int\n",
            )],
            &[(
                "platform.kt",
                "internal actual fun open(): Int = 1\nprivate actual fun hidden(): Int = 1\nprivate actual fun closed(): Int = 1\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
        ],
    );
}

#[test]
fn an_actual_property_less_visible_than_its_expect_is_named_incompatible_visibility() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityProperty",
            &[("common.kt", "expect val shown: Int\n")],
            &[("platform.kt", "internal actual val shown: Int get() = 1\n")],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY"],
    );
}

#[test]
fn an_actual_member_less_visible_than_its_expect_is_named_incompatible_visibility() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityMember",
            &[(
                "common.kt",
                "expect class Box {\n    fun a(): Int\n    val b: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Box {\n    internal actual fun a(): Int = 1\n    private actual val b: Int = 1\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
        ],
    );
}

/// Beside a final expect class the actual may be more visible; beside an open one it may not.
#[test]
fn a_more_visible_actual_is_accepted_only_beside_a_final_expect_class() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityMoreVisible",
            &[(
                "common.kt",
                "internal expect fun wider(): Int\nexpect class Final {\n    internal fun a(): Int\n}\nexpect open class Open {\n    internal open fun a(): Int\n    protected open fun b(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual fun wider(): Int = 1\nactual class Final {\n    actual fun a(): Int = 1\n}\nactual open class Open {\n    actual open fun a(): Int = 1\n    protected actual open fun b(): Int = 1\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY"],
    );
}

#[test]
fn a_pair_that_differs_in_names_result_and_visibility_reports_all_three_in_order() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityAllThree",
            &[("common.kt", "expect fun t(a: Int): Int\n")],
            &[(
                "platform.kt",
                "internal actual fun t(b: Int): String = \"\"\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
        ],
    );
}

#[test]
fn an_actual_with_the_visibility_of_its_expect_is_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedVisibilityEqual",
        &[(
            "common.kt",
            "internal expect fun a(): Int\nexpect class Box {\n    internal fun b(): Int\n}\nexpect open class Open {\n    protected open fun c(): Int\n}\n",
        )],
        &[(
            "platform.kt",
            "internal actual fun a(): Int = 1\nactual class Box {\n    internal actual fun b(): Int = 1\n}\nactual open class Open {\n    protected actual open fun c(): Int = 1\n}\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "an equal visibility is no incompatibility"
    );
}

#[test]
fn an_override_that_writes_no_visibility_has_the_visibility_it_overrides() {
    assert_named_identical(
        named_split_reports(
            "NamedVisibilityInheritedOverride",
            &[(
                "common.kt",
                "open class Base {\n    protected open fun f(): Int = 0\n    internal open fun g(): Int = 0\n}\nexpect open class Box : Base {\n    protected override fun f(): Int\n    override fun g(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual open class Box : Base() {\n    actual override fun f(): Int = 1\n    actual override fun g(): Int = 1\n}\n",
            )],
        ),
        &[],
    );
}
