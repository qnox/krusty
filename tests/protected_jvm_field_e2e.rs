//! A `protected` `@JvmField` property is a protected field, as a public or internal one is a
//! public field: kotlinc emits no accessors for it, so a subclass in another file reads and writes
//! the field, and a companion's is hoisted to the outer class as a `protected static` field.

use super::common;

/// The named classes are byte-identical to kotlinc's when the module is compiled by both.
fn assert_classes_like_kotlinc(sources: &[(&str, &str)], names: &[&str]) {
    let classes = common::classes_against_kotlinc_module(sources);
    for name in names {
        let reference = classes
            .reference
            .get(*name)
            .expect("kotlinc writes the class");
        let krusty = classes.krusty.get(*name).expect("krusty writes the class");
        assert!(
            reference == krusty,
            "{}",
            classes
                .differences()
                .into_iter()
                .filter(|difference| difference.starts_with(&format!("{name} ")))
                .collect::<Vec<_>>()
                .join("\n\n")
        );
    }
}

const MEMBER_PARENT: &str =
    include_str!("box_regressions/aSubclassInAnotherFileAccessesAProtectedJvmField.kt");

const MEMBER_CHILD: &str =
    include_str!("box_regressions/aSubclassInAnotherFileAccessesAProtectedJvmField.kt");

/// The declaring class publishes protected fields and no accessors.
#[test]
fn a_protected_jvm_field_is_a_protected_field_without_accessors() {
    assert_classes_like_kotlinc(
        &[
            (
                "Parent.kt",
                &common::program_file(MEMBER_PARENT, "Parent.kt"),
            ),
            ("Child.kt", &common::program_file(MEMBER_CHILD, "Child.kt")),
        ],
        &["Parent"],
    );
}

const COMPANION_OWNER: &str =
    include_str!("box_regressions/aSubclassInAnotherFileReadsAProtectedCompanionJvmField.kt");

const COMPANION_USER: &str =
    include_str!("box_regressions/aSubclassInAnotherFileReadsAProtectedCompanionJvmField.kt");

/// A companion's protected `@JvmField` is a protected static field of the outer class, which a
/// subclass in another file reads.
#[test]
fn a_protected_companion_jvm_field_is_a_protected_static_of_the_outer_class() {
    assert_classes_like_kotlinc(
        &[
            (
                "Owner.kt",
                &common::program_file(COMPANION_OWNER, "Owner.kt"),
            ),
            ("User.kt", &common::program_file(COMPANION_USER, "User.kt")),
        ],
        &["Owner", "Owner$Companion", "User", "UserKt"],
    );
}

// The JVM grants a protected member to its package and to a subclass accessing it on its own
// receiver. The fixtures above share the default package, so they never reach that check; the
// ones below put the subclass in another package.

const PACKAGED_PARENT: &str = include_str!(
    "box_regressions/aCrossPackageSubclassAccessesAProtectedJvmFieldFromNestedCode.kt"
);

/// Code nested in the subclass only: the subclass's own reads name the field by its receiver's
/// class in kotlinc's output, which krusty does not yet do for any inherited field.
const BRIDGED_CHILD: &str = "\
package b

import a.Parent

class Child : Parent() {
    fun fromObject(): Runnable = object : Runnable {
        override fun run() {
            depth += 1
        }
    }

    inner class Nested {
        fun read(): Int = depth
    }
}
";

/// An anonymous object or inner class inside a subclass in another package, which the JVM does
/// not grant protected access, goes through kotlinc's `access$get<X>$p`/`access$set<X>$p` bridges
/// on the subclass.
#[test]
fn a_cross_package_subclass_bridges_its_nested_protected_jvm_field_accesses() {
    assert_classes_like_kotlinc(
        &[
            (
                "a/Parent.kt",
                &common::program_file(PACKAGED_PARENT, "a/Parent.kt"),
            ),
            ("b/Child.kt", BRIDGED_CHILD),
        ],
        &[
            "a/Parent",
            "b/Child",
            "b/Child$fromObject$1",
            "b/Child$Nested",
        ],
    );
}
