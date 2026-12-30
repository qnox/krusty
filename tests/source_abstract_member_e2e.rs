//! A concrete class whose supertypes Kotlin declares in this module must implement every abstract
//! member they leave open. The complete reports are compared with kotlinc.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_class_leaves_interface_members_open() {
    assert_matches_kotlinc(
        "interface I { fun f(); val p: Int }\n\
         class A : I\n\
         object O : I\n\
         class H { companion object : I }\n",
    );
}

#[test]
fn a_class_leaves_base_class_members_open() {
    assert_matches_kotlinc(
        "abstract class B { abstract fun g() }\n\
         class C : B()\n\
         abstract class D : B()\n\
         class E : D()\n",
    );
}

#[test]
fn a_class_with_some_members_implemented_reports_the_rest() {
    assert_matches_kotlinc(
        "interface I { fun f(); fun g(): Int; var v: String }\n\
         class A : I { override fun g() = 1 }\n",
    );
}

#[test]
fn delegation_implements_members_through_any_subclass() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/sourceDelegationImplementsAbstractMembers.kt"),
        "source_abstract_member_delegation",
    );
}

#[test]
fn abstract_classes_and_interfaces_owe_nothing() {
    common::expect_box_same_as_kotlinc(
        include_str!("box_regressions/abstractClassesAndInterfacesOweNothing.kt"),
        "source_abstract_member_owes_nothing",
    );
}

/// A subclass that adds an interface with a member the inherited delegation already implements.
/// The Wasm backends do not yet resolve the delegated forwarder for the added interface, so the
/// program stays out of the shared regression inventory until they do.
#[test]
fn an_inherited_delegation_implements_a_member_of_an_added_interface() {
    common::expect_box_same_as_kotlinc(
        "interface I { fun f(): String }\n\
         interface J { fun f(): String }\n\
         object Delegate : I { override fun f() = \"OK\" }\n\
         open class A(i: I) : I by i\n\
         class B(i: I) : A(i), J\n\
         fun box() = B(Delegate).f()\n",
        "source_abstract_member_inherited_delegation",
    );
}
