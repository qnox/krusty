//! An override may not be less visible than a member it overrides: `CANNOT_WEAKEN_ACCESS_PRIVILEGE`
//! when it is narrower, `CANNOT_CHANGE_ACCESS_PRIVILEGE` when it is neither narrower nor wider
//! (`protected` against `internal`). With diagnostic names rendered, krusty prints kotlinc's
//! complete errors for each: name, message and position.

use super::common;

const VISIBILITIES: [&str; 3] = ["public", "protected", "internal"];

fn assert_accepted(source: &str) {
    common::assert_accepted_like_kotlinc(source);
}

fn assert_matches_kotlinc(source: &str) {
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", source)]);
}

/// One open class per overridden visibility, declaring `members` at that visibility.
fn overridden_classes(members: &str) -> String {
    VISIBILITIES
        .iter()
        .map(|visibility| {
            let members = members.replace("VIS", visibility);
            format!("open class A_{visibility} {{\n{members}}}\n")
        })
        .collect()
}

#[test]
fn a_function_override_is_compared_with_the_visibility_it_overrides() {
    let mut source = overridden_classes("    VIS open fun f() {}\n");
    for overridden in VISIBILITIES {
        for written in ["public", "protected", "internal", "private", ""] {
            let name = if written.is_empty() { "none" } else { written };
            source.push_str(&format!(
                "class B_{overridden}_{name} : A_{overridden}() {{\n    {written} override fun f() {{}}\n}}\n"
            ));
        }
    }
    assert_matches_kotlinc(&source);
}

#[test]
fn a_property_override_is_compared_at_its_modifier() {
    let mut source =
        overridden_classes("    VIS open val pv: Int = 0\n    VIS open var pw: Int = 0\n");
    for overridden in VISIBILITIES {
        for written in ["public", "protected", "internal", "private", ""] {
            let name = if written.is_empty() { "none" } else { written };
            source.push_str(&format!(
                "class P_{overridden}_{name} : A_{overridden}() {{\n    {written} override val pv: Int = 1\n    {written} override var pw: Int = 1\n}}\n"
            ));
        }
    }
    assert_matches_kotlinc(&source);
}

#[test]
fn a_written_setter_is_compared_with_the_overridden_setter() {
    let mut source = overridden_classes("    VIS open var pw: Int = 0\n");
    for (overridden, setters) in [
        ("public", &["protected", "internal", "private"][..]),
        ("protected", &["protected", "private"][..]),
        ("internal", &["internal", "private"][..]),
    ] {
        for setter in setters {
            source.push_str(&format!(
                "class S_{overridden}_{setter} : A_{overridden}() {{\n    override var pw: Int = 1\n        {setter} set\n}}\n"
            ));
        }
    }
    assert_matches_kotlinc(&source);
}

/// A `val` has no setter to override, so a `var` that narrows its own setter is accepted.
#[test]
fn a_var_overriding_a_val_may_narrow_its_setter() {
    assert_accepted(
        "interface Tr { val roundTrips: Long; val closed: Boolean }\n\
         class Impl : Tr {\n\
         \x20   override var roundTrips = 0L\n\
         \x20       private set\n\
         \x20   override var closed = false\n\
         \x20       private set\n\
         }\n\
         abstract class Ab { abstract val n: Int; protected abstract val m: Int }\n\
         class Cd : Ab() {\n\
         \x20   override var n = 0\n\
         \x20       protected set\n\
         \x20   override var m = 0\n\
         \x20       private set\n\
         }\n",
    );
}

#[test]
fn each_accessor_is_reported_where_it_is_written() {
    assert_matches_kotlinc(
        "open class A {\n\
         \x20   open val pv: Int = 0\n\
         \x20   open var pw: Int = 0\n\
         \x20   open var px: Int = 0\n\
         \x20   protected open var py: Int = 0\n\
         \x20   open val pz: Int = 0\n\
         \x20   open val pq: Int = 0\n\
         }\n\
         class B1 : A() {\n\
         \x20   internal override val pv: Int get() = 1\n\
         \x20   internal override var pw: Int\n\
         \x20       get() = 1\n\
         \x20       set(value) {}\n\
         \x20   internal override var px: Int = 1\n\
         \x20       private set\n\
         \x20   override var py: Int = 1\n\
         \x20   override val pz: Int get() = 1\n\
         }\n\
         class B2 : A() {\n\
         \x20   override var pw: Int\n\
         \x20       get() = 1\n\
         \x20       internal set(value) {}\n\
         \x20   override var px: Int\n\
         \x20       get() = 1\n\
         \x20       private set(value) {}\n\
         }\n\
         class B3 : A() {\n\
         \x20   private override val pz: Int get() = 1\n\
         \x20   protected override var py: Int = 2\n\
         \x20       protected set\n\
         \x20   protected override val pq: Int\n\
         \x20       protected get() = 1\n\
         }\n",
    );
}

#[test]
fn a_primary_constructor_property_is_reported_at_its_modifier() {
    assert_matches_kotlinc(
        "interface J { val a: Int; var b: Int }\n\
         class Y(override val a: Int, protected override var b: Int) : J\n\
         class Y2(internal override val a: Int, override var b: Int) : J\n\
         class Y3(override val a: Int, override var b: Int) : J\n",
    );
}

#[test]
fn members_of_any_and_final_members_are_overridden_members() {
    assert_matches_kotlinc(
        "open class F { fun g() {} ; open fun h() {} }\n\
         class X3 : F() { internal override fun g() {} }\n\
         class X4 : F() { internal final override fun h() {} }\n\
         class X5 { protected override fun toString() = \"\" }\n\
         class X6 { internal override fun equals(other: Any?) = true; internal override fun hashCode() = 1 }\n\
         data class Dd(internal val z: Int) { private override fun toString() = \"\" }\n",
    );
}

#[test]
fn the_first_incomparable_member_is_named_before_a_wider_one() {
    assert_matches_kotlinc(
        "open class C { internal open fun foo() {} }\n\
         interface T { fun foo() {} }\n\
         open class C2 { protected open fun foo() {} }\n\
         class D1 : C(), T { protected override fun foo() {} }\n\
         class D2 : T, C() { protected override fun foo() {} }\n\
         class D3 : T, C() { internal override fun foo() {} }\n\
         class D4 : C2(), T { internal override fun foo() {} }\n\
         class D5 : T, C2() { internal override fun foo() {} }\n\
         class D6 : C2(), T { override fun foo() {} }\n\
         class D7 : C2(), T { public override fun foo() {} }\n",
    );
}

#[test]
fn the_first_of_several_weaker_members_is_named_whatever_the_declaration_order() {
    assert_matches_kotlinc(
        "interface T1 { fun f() }\n\
         interface T2 { fun f() }\n\
         class X1 : T1, T2 { internal override fun f() {} }\n\
         class X2 : T2, T1 { internal override fun f() {} }\n",
    );
}

#[test]
fn the_widest_of_several_weaker_members_is_named() {
    assert_matches_kotlinc(
        "open class C { protected open fun foo() {} }\n\
         open class C3 { internal open fun foo() {} }\n\
         interface T { fun foo() {} }\n\
         class A : C(), T { private override fun foo() {} }\n\
         class B : T, C() { private override fun foo() {} }\n\
         class A3 : C3(), T { private override fun foo() {} }\n\
         class B3 : T, C3() { private override fun foo() {} }\n",
    );
}

/// An incomparable pair only meets in an invalid program (an interface cannot declare a
/// `protected` member), where kotlinc gives the override the last member's visibility.
#[test]
fn an_override_of_an_incomparable_pair_takes_the_last_visibility() {
    assert_matches_kotlinc(
        "open class C { internal open fun foo() {} }\n\
         interface T { protected fun foo() {} }\n\
         class G : C(), T { override fun foo() {} }\n\
         class G2 : T, C() { override fun foo() {} }\n\
         open class C5 { protected open fun foo() {} }\n\
         interface T5 { internal fun foo() {} }\n\
         class G5 : C5(), T5 { override fun foo() {} }\n\
         class G6 : T5, C5() { override fun foo() {} }\n",
    );
}

#[test]
fn a_method_of_an_enum_entry_is_compared_with_the_enum_member_it_overrides() {
    assert_matches_kotlinc(
        "interface Base { fun inh() {} }\n\
         enum class E : Base {\n\
         \x20   A {\n\
         \x20       internal override fun m() {}\n\
         \x20       protected override fun n() {}\n\
         \x20       override fun o() {}\n\
         \x20       private override fun inh() {}\n\
         \x20       internal override fun toString() = \"\"\n\
         \x20   },\n\
         \x20   B {\n\
         \x20       override fun m() {}\n\
         \x20       public override fun n() {}\n\
         \x20       override fun o() {}\n\
         \x20   };\n\
         \x20   abstract fun m()\n\
         \x20   protected open fun n() {}\n\
         \x20   internal open fun o() {}\n\
         }\n",
    );
}

#[test]
fn only_the_nearest_declaration_of_an_overridden_member_counts() {
    assert_matches_kotlinc(
        "interface I0 { fun f() }\n\
         interface I1 : I0 { override fun f() {} }\n\
         class Z : I1 { internal override fun f() {} }\n\
         open class Base { open fun f() {} }\n\
         open class Mid : Base() { protected override fun f() {} }\n\
         class Low : Mid() { override fun f() {} }\n\
         class Low2 : Mid() { public override fun f() {} }\n\
         class Low3 : Mid() { internal override fun f() {} }\n",
    );
}

#[test]
fn the_owner_is_named_by_its_declared_name() {
    assert_matches_kotlinc(
        "package sample\n\
         class Outer { open class In { protected open fun x() {} }\n\
         \x20 inner class In2 : In() { internal override fun x() {} } }\n\
         class G<X> { open class H<Y> { open fun x() {} } }\n\
         class I2 : G.H<Int>() { protected override fun x() {} }\n\
         fun loc() { open class L { open fun x() {} }; class M : L() { protected override fun x() {} }\n\
         \x20 val o = object : L() { internal override fun x() {} } }\n\
         open class C { protected open fun bar() {} ; protected open val p: Int = 1 }\n\
         object Ob : C() { internal override fun bar() {} ; internal override val p: Int = 2 }\n",
    );
}

#[test]
fn a_suppressed_override_is_not_reported() {
    assert_matches_kotlinc(
        "open class A { open fun f() {} ; open fun g() {} }\n\
         class B : A() {\n\
         \x20   @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\")\n\
         \x20   internal override fun f() {}\n\
         \x20   internal override fun g() {}\n\
         }\n\
         open class P {\n\
         \x20   open val a: Int = 0\n\
         \x20   open val b: Int = 0\n\
         \x20   open var w: Int = 1\n\
         \x20   protected open var c: Int = 1\n\
         \x20   open val g: Int = 0\n\
         \x20   open val String.e: Int get() = 1\n\
         \x20   open var String.v: Int get() = 1; set(value) {}\n\
         }\n\
         class Q : P() {\n\
         \x20   @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\")\n\
         \x20   internal override val a: Int = 1\n\
         \x20   internal override val b: Int = 1\n\
         \x20   override var w: Int = 2\n\
         \x20       @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") private set\n\
         \x20   @set:Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\")\n\
         \x20   internal override var c: Int = 2\n\
         \x20       private set\n\
         \x20   internal override val g: Int\n\
         \x20       @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") get() = 1\n\
         \x20   @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\")\n\
         \x20   internal override val String.e: Int get() = 2\n\
         \x20   override var String.v: Int\n\
         \x20       get() = 2\n\
         \x20       @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") private set(value) {}\n\
         }\n\
         class R(\n\
         \x20   @Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") internal override val a: Int,\n\
         \x20   @get:Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") protected override var w: Int,\n\
         ) : P()\n\
         class R2(@set:Suppress(\"CANNOT_WEAKEN_ACCESS_PRIVILEGE\") protected override var w: Int) : P()\n",
    );
}

#[test]
fn an_extension_property_override_is_compared_with_the_visibility_it_overrides() {
    assert_matches_kotlinc(
        "interface J {\n\
         \x20   val String.e: Int\n\
         \x20   var String.v: Int\n\
         \x20   val Int.e: Int\n\
         }\n\
         interface G<T> {\n\
         \x20   val T.ge: Int\n\
         }\n\
         open class B {\n\
         \x20   protected open var String.sv: Int get() = 1; set(value) {}\n\
         }\n\
         class E : J, G<String>, B() {\n\
         \x20   internal override val String.e get() = 1\n\
         \x20   override val Int.e get() = 1\n\
         \x20   override var String.v\n\
         \x20       get() = 1\n\
         \x20       private set(value) {}\n\
         \x20   internal override val String.ge get() = 1\n\
         \x20   internal override var String.sv\n\
         \x20       get() = 2\n\
         \x20       private set(value) {}\n\
         }\n",
    );
}

/// An `internal` member of another module is not visible here, so it is not a member the
/// override must stay as visible as.
#[test]
fn an_internal_member_of_another_module_is_not_an_overridden_member() {
    let Some(library) = common::kotlinc_library(
        "package lib\n\
         open class Base {\n\
         \x20   internal open fun hidden() {}\n\
         \x20   open fun shown() {}\n\
         }\n",
    ) else {
        return; // toolchain not provisioned
    };
    common::assert_error_blocks_match_kotlinc_against(
        &[(
            "test.kt",
            "import lib.Base\n\
             class Impl : Base() {\n\
             \x20   internal override fun shown() {}\n\
             \x20   private fun hidden() {}\n\
             }\n",
        )],
        &library,
    );
}
