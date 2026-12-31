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

/// A generic class's delegation implements the members of an interface a subclass adds, at the
/// type arguments the subclass gives it.
#[test]
fn a_generic_superclass_delegation_implements_an_added_interface() {
    assert_matches_kotlinc(
        "interface Source<T> { val first: T; val T.twice: T; fun kept(element: T): List<T> }\n\
         open class Same<A>(source: Source<A>) : Source<A> by source\n\
         open class Pairs<K, V>(source: Source<Map<K, V>>) : Same<Map<K, V>>(source)\n\
         interface Kept<X> { val X.twice: X; fun kept(element: X): List<X> }\n\
         interface Extra { val Int.half: Int; fun kept(element: String): List<Int> }\n\
         class Whole(source: Source<Int>) : Same<Int>(source), Kept<Int>\n\
         class Generic<B>(source: Source<B>) : Same<B>(source), Kept<B>\n\
         class Mapped(source: Source<Map<String, Int>>) :\n\
             Pairs<String, Int>(source), Kept<Map<String, Int>>\n\
         class Partial(source: Source<Int>) : Same<Int>(source), Kept<Int>, Extra\n",
    );
}

/// The delegated member's own type parameter is bounded by the class's, so the argument a subclass
/// gives decides whether the member's parameter admits null.
#[test]
fn a_delegated_member_bounded_by_the_class_parameter_is_implemented_at_its_argument() {
    assert_matches_kotlinc(
        "interface Source<E> { val <T : E> T.same: T; fun <T : E, U : T> kept(first: T, second: U): T }\n\
         open class Same<A>(source: Source<A>) : Source<A> by source\n\
         interface Kept<X> { fun <V : X, W : V> kept(first: V, second: W): V }\n\
         class Whole(source: Source<String>) : Same<String>(source)\n\
         class Added(source: Source<String>) : Same<String>(source), Kept<String>\n\
         class Nullable(source: Source<String?>) : Same<String?>(source), Kept<String?>\n\
         interface Extra { fun extra(): Int }\n\
         class Partial(source: Source<String>) : Same<String>(source), Extra\n",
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

#[test]
fn an_inherited_delegation_implements_a_member_of_an_added_interface() {
    common::expect_box_same_as_kotlinc(
        include_str!(
            "box_regressions/inheritedDelegationImplementsAbstractMemberOfAddedInterface.kt"
        ),
        "source_abstract_member_inherited_delegation",
    );
}

#[test]
fn a_generic_delegation_implements_a_member_of_an_added_interface() {
    common::expect_box_same_as_kotlinc(
        include_str!(
            "box_regressions/genericDelegationImplementsAbstractMemberOfAddedInterface.kt"
        ),
        "source_abstract_member_generic_inherited_delegation",
    );
}
