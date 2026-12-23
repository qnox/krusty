//! Derived bridge emission and deduplication order follows left-to-right source supertype DFS
//! preorder, matching `kotlinc`'s `BridgeLowering`.

use super::common;

fn assert_module_byte_identical_and_ok(sources: &[(&str, &str)]) {
    assert_eq!(
        common::compile_and_run_files_with_stdlib(sources),
        Some("OK".to_string())
    );
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn deep_fake_override_tree_bridges_follow_declaration_dfs_order() {
    let src = r#"
open class A {
    open fun foo(): CharSequence = "OK"
}
interface B { fun foo(): Any }
interface C { fun foo(): Any }
interface E { fun foo(): Any }
interface F { fun foo(): Any }
interface H { fun foo(): String }
interface I { fun foo(): String }

open class D : A(), B, C
open class G : D(), E, F
class J : G(), H, I {
    override fun foo(): String = "OK"
}

fun box(): String {
    val a: A = J()
    val b: B = J()
    val c: C = J()
    val e: E = J()
    val f: F = J()
    val h: H = J()
    val i: I = J()
    val j = J()
    if (a.foo() != "OK") return "FAIL: A"
    if (b.foo() != "OK") return "FAIL: B"
    if (c.foo() != "OK") return "FAIL: C"
    if (e.foo() != "OK") return "FAIL: E"
    if (f.foo() != "OK") return "FAIL: F"
    if (h.foo() != "OK") return "FAIL: H"
    if (i.foo() != "OK") return "FAIL: I"
    if (j.foo() != "OK") return "FAIL: J"
    return "OK"
}
"#;
    assert_module_byte_identical_and_ok(&[("BridgeTree.kt", src)]);
}

#[test]
fn interface_and_superclass_bridges_follow_declaration_dfs_order() {
    let src = r#"
interface IAny { fun foo(): Any }
interface ICS { fun foo(): CharSequence }
interface IDeepCS : ICS
interface IDeepAny : IAny

open class A { open fun foo(): CharSequence = "OK" }
open class D : A()

class J1 : IAny, D() { override fun foo(): String = "OK" }
class J2 : D(), IAny { override fun foo(): String = "OK" }
class K1 : IDeepCS, IAny { override fun foo(): String = "OK" }
class K2 : IAny, IDeepCS { override fun foo(): String = "OK" }
class K3 : IDeepAny, ICS { override fun foo(): String = "OK" }
class K4 : ICS, IDeepAny { override fun foo(): String = "OK" }

fun box(): String {
    val j1: J1 = J1()
    val j2: J2 = J2()
    val k1: K1 = K1()
    val k2: K2 = K2()
    val k3: K3 = K3()
    val k4: K4 = K4()
    if ((j1 as IAny).foo() != "OK" || (j1 as A).foo() != "OK") return "FAIL: J1"
    if ((j2 as IAny).foo() != "OK" || (j2 as A).foo() != "OK") return "FAIL: J2"
    if ((k1 as ICS).foo() != "OK" || (k1 as IAny).foo() != "OK") return "FAIL: K1"
    if ((k2 as ICS).foo() != "OK" || (k2 as IAny).foo() != "OK") return "FAIL: K2"
    if ((k3 as ICS).foo() != "OK" || (k3 as IAny).foo() != "OK") return "FAIL: K3"
    if ((k4 as ICS).foo() != "OK" || (k4 as IAny).foo() != "OK") return "FAIL: K4"
    return "OK"
}
"#;
    assert_module_byte_identical_and_ok(&[("SupertypeDeclOrder.kt", src)]);
}

#[test]
fn diamond_function_and_property_bridges_follow_declaration_dfs_order() {
    let src = r#"
interface IA { fun foo(): Any; val p: Any }
interface IB : IA { override fun foo(): CharSequence; override val p: CharSequence }
class C1 : IB, IA { override fun foo(): String = "OK"; override val p: String = "OK" }
class C2 : IA, IB { override fun foo(): String = "OK"; override val p: String = "OK" }

interface X { fun f(): Any }
interface Y : X { override fun f(): CharSequence }
interface Z : Y
class D1 : Z, X { override fun f(): String = "OK" }
class D2 : X, Z { override fun f(): String = "OK" }

fun box(): String {
    val c1 = C1()
    val c2 = C2()
    val d1 = D1()
    val d2 = D2()
    if ((c1 as IA).foo() != "OK" || (c1 as IB).foo() != "OK") return "FAIL: C1 fun"
    if ((c1 as IA).p != "OK" || (c1 as IB).p != "OK") return "FAIL: C1 prop"
    if ((c2 as IA).foo() != "OK" || (c2 as IB).foo() != "OK") return "FAIL: C2 fun"
    if ((c2 as IA).p != "OK" || (c2 as IB).p != "OK") return "FAIL: C2 prop"
    if ((d1 as X).f() != "OK" || (d1 as Y).f() != "OK") return "FAIL: D1"
    if ((d2 as X).f() != "OK" || (d2 as Y).f() != "OK") return "FAIL: D2"
    return "OK"
}
"#;
    assert_module_byte_identical_and_ok(&[("DiamondBridgeOrder.kt", src)]);
}

#[test]
fn inherited_implementation_bridges_follow_declaration_dfs_order() {
    let src = r#"
open class BaseStr { fun g(): String = "OK" }
interface GAny { fun g(): Any }
interface GCS { fun g(): CharSequence }
interface GDeepCS : GCS

class E1 : GDeepCS, GAny, BaseStr()
class E2 : GAny, GDeepCS, BaseStr()
class E3 : BaseStr(), GDeepCS, GAny

fun box(): String {
    val e1 = E1()
    val e2 = E2()
    val e3 = E3()
    if ((e1 as GAny).g() != "OK" || (e1 as GCS).g() != "OK") return "FAIL: E1"
    if ((e2 as GAny).g() != "OK" || (e2 as GCS).g() != "OK") return "FAIL: E2"
    if ((e3 as GAny).g() != "OK" || (e3 as GCS).g() != "OK") return "FAIL: E3"
    return "OK"
}
"#;
    assert_module_byte_identical_and_ok(&[("InheritedBridgeOrder.kt", src)]);
}

#[test]
fn bridge_parameter_names_and_local_classes_follow_declaration_dfs_order() {
    let src = r#"
open class A { open fun foo(aParam: CharSequence): CharSequence = aParam }
interface B { fun foo(bParam: CharSequence): Any }
interface E { fun foo(eParam: CharSequence): Any }
open class D : A(), B
open class G : D(), E
class J : G() { override fun foo(jParam: CharSequence): String = "OK" }

interface GA<T> { fun bar(gaParam: T): Any }
interface GE<T> { fun bar(geParam: T): Any }
interface GD : GA<String>
interface GG : GD, GE<String>
class K : GG { override fun bar(kParam: String): String = "OK" }

interface LA { fun baz(): Any }
open class LB { open fun baz(): CharSequence = "OK" }
open class LD : LB()

fun box(): String {
    val j = J()
    val k = K()
    class Local1 : LA, LD() { override fun baz(): String = "OK" }
    class Local2 : LD(), LA { override fun baz(): String = "OK" }
    val l1 = Local1()
    val l2 = Local2()
    if ((j as A).foo("x") != "OK" || (j as B).foo("x") != "OK" || (j as E).foo("x") != "OK") return "FAIL: J"
    if ((k as GA<String>).bar("x") != "OK" || (k as GE<String>).bar("x") != "OK") return "FAIL: K"
    if ((l1 as LA).baz() != "OK" || (l1 as LB).baz() != "OK") return "FAIL: L1"
    if ((l2 as LA).baz() != "OK" || (l2 as LB).baz() != "OK") return "FAIL: L2"
    return "OK"
}
"#;
    assert_module_byte_identical_and_ok(&[("BridgeParamNamesDfs.kt", src)]);
}
