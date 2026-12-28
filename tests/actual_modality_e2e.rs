//! `EXPECT_ACTUAL_INCOMPATIBLE_MODALITY`: an actual whose modality its expect does not allow.

use super::no_expect_for_actual_e2e::{assert_named_identical, named_split_reports};

#[test]
fn a_final_actual_of_an_open_expect_member_is_named_incompatible_modality() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityFinal",
            &[(
                "common.kt",
                "expect open class Box {\n    open fun a(): Int\n    open val b: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual open class Box {\n    actual fun a(): Int = 1\n    actual val b: Int = 1\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
        ],
    );
}

#[test]
fn an_abstract_and_an_open_member_are_not_each_others_actual() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityAbstract",
            &[(
                "common.kt",
                "expect abstract class Box {\n    abstract fun a(): Int\n    open fun b(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual abstract class Box {\n    actual open fun a(): Int = 1\n    actual abstract fun b(): Int\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
        ],
    );
}

#[test]
fn an_interface_member_with_a_body_is_not_the_actual_of_one_without() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityInterface",
            &[(
                "common.kt",
                "expect interface Face {\n    fun a(): Int\n    fun b(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual interface Face {\n    actual fun a(): Int = 1\n    actual fun b(): Int\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_MODALITY"],
    );
}

#[test]
fn an_override_is_open_unless_written_final() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityOverride",
            &[(
                "common.kt",
                "interface Base {\n    fun o(): Int\n    fun p(): Int\n}\nexpect open class Open : Base {\n    override fun o(): Int\n    final override fun p(): Int\n}\nexpect class Closed : Base {\n    override fun o(): Int\n    override fun p(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual open class Open : Base {\n    final actual override fun o(): Int = 1\n    actual override fun p(): Int = 1\n}\nactual class Closed : Base {\n    actual override fun o(): Int = 1\n    actual final override fun p(): Int = 1\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_MODALITY"],
    );
}

#[test]
fn a_pair_that_differs_in_modality_names_result_and_visibility_reports_all_in_order() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityAllFour",
            &[(
                "common.kt",
                "expect open class Box {\n    open fun f(a: Int): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual open class Box {\n    internal actual fun f(b: Int): String = \"\"\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_MODALITY",
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_VISIBILITY",
        ],
    );
}

#[test]
fn an_open_actual_of_a_final_expect_member_and_equal_modalities_are_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedModalityAccepted",
        &[(
            "common.kt",
            "expect abstract class Box {\n    fun a(): Int\n    open fun b(): Int\n    abstract fun c(): Int\n}\nexpect fun top(): Int\n",
        )],
        &[(
            "platform.kt",
            "actual abstract class Box {\n    actual open fun a(): Int = 1\n    actual open fun b(): Int = 1\n    actual abstract fun c(): Int\n}\nactual fun top(): Int = 1\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(reference.is_empty(), "no modality is incompatible here");
}

#[test]
fn a_java_class_that_overrides_an_actual_interface_member_answers_for_the_alias() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityJavaAlias",
            &[(
                "common.kt",
                "expect interface Speaker {\n    override fun toString(): String\n}\nexpect class Loud : Speaker {\n    override fun toString(): String\n}\n",
            )],
            &[
                (
                    "LoudImpl.java",
                    "public class LoudImpl implements Speaker {\n    public String toString() {\n        return \"loud\";\n    }\n}\n",
                ),
                (
                    "platform.kt",
                    "actual interface Speaker {\n    actual override fun toString(): String\n}\nactual typealias Loud = LoudImpl\n",
                ),
            ],
        ),
        &[],
    );
}

#[test]
fn an_expect_interface_member_written_open_is_open_without_a_body() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityExpectOpenInterface",
            &[(
                "common.kt",
                "expect interface Base {\n    open fun foo(): String\n    fun bar(): String\n}\n",
            )],
            &[(
                "platform.kt",
                "actual interface Base {\n    actual fun foo(): String = \"foo\"\n    actual fun bar(): String = \"bar\"\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_MODALITY"],
    );
}

#[test]
fn an_expect_interface_property_written_open_is_open_without_a_getter() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityExpectOpenProperty",
            &[(
                "common.kt",
                "expect interface Face {\n    open val value: Int\n}\nexpect interface Plain {\n    val plain: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual interface Face {\n    actual val value: Int get() = 1\n}\nactual interface Plain {\n    actual val plain: Int get() = 1\n}\n",
            )],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_MODALITY"],
    );
}

#[test]
fn a_member_of_a_class_that_cannot_be_subclassed_is_final_whatever_it_writes() {
    assert_named_identical(
        named_split_reports(
            "NamedModalityFinalOwner",
            &[(
                "common.kt",
                "expect class K {\n    open fun a(): Int\n}\nexpect class K2 {\n    fun b(): Int\n}\nexpect enum class E {\n    X;\n    open fun q()\n}\nexpect enum class E2 {\n    X;\n    fun r()\n}\nexpect object O {\n    open fun o()\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class K {\n    actual fun a(): Int = 1\n}\nactual class K2 {\n    actual open fun b(): Int = 1\n}\nactual enum class E {\n    X;\n    actual fun q() {}\n}\nactual enum class E2 {\n    X;\n    actual open fun r() {}\n}\nactual object O {\n    actual fun o() {}\n}\n",
            )],
        ),
        &[],
    );
}
