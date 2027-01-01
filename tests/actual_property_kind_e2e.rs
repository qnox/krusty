//! `EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND`: an actual `val` of an expect `var`, or the reverse.

use super::no_expect_for_actual_e2e::{assert_named_identical, named_split_reports};

#[test]
fn a_var_actual_of_a_val_expect_and_the_reverse_are_named_incompatible_property_kind() {
    assert_named_identical(
        named_split_reports(
            "NamedPropertyKindTopLevel",
            &[("common.kt", "expect val up: Int\nexpect var down: Int\n")],
            &[(
                "platform.kt",
                "actual var up: Int = 1\nactual val down: Int = 1\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND",
            "EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND",
        ],
    );
}

#[test]
fn a_member_property_of_another_kind_is_named_at_the_property() {
    assert_named_identical(
        named_split_reports(
            "NamedPropertyKindMember",
            &[(
                "common.kt",
                "expect class Box {\n    val up: Int\n    var down: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Box {\n    actual var up: Int = 1\n    actual val down: Int = 1\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND",
            "EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND",
        ],
    );
}

#[test]
fn a_getter_only_property_is_a_val_and_matches() {
    assert_named_identical(
        named_split_reports(
            "NamedPropertyKindGetter",
            &[("common.kt", "expect class Box {\n    val z: Int\n}\n")],
            &[(
                "platform.kt",
                "actual class Box {\n    actual val z: Int get() = 1\n}\n",
            )],
        ),
        &[],
    );
}

#[test]
fn every_reason_is_listed_in_kotlincs_order() {
    assert_named_identical(
        named_split_reports(
            "NamedPropertyKindAllReasons",
            &[(
                "common.kt",
                "expect open class A {\n    open val x: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual open class A {\n    internal actual var x: Long = 1L\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_PROPERTY_KIND",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
        ],
    );
}
