//! Classes extending Java's collections over value class elements: the members the class inherits
//! take and answer carriers, and the entries under the Java names box and unbox them.

use super::common;

/// PLATFORM-SPECIFIC: only the JVM's `HashMap`, `ArrayList` and `HashSet` are open Java classes.
#[test]
fn java_collections_of_values_are_kotlincs() {
    let source = r#"
@JvmInline value class Name(val text: String)
@JvmInline value class Count(val value: Int)
class NameMap : HashMap<Name, Name>()
class CountMap : HashMap<Count, UInt>()
class NameToCount : LinkedHashMap<Name, Count>()
@JvmInline value class Anything(val value: Any)
class Words : ArrayList<Name>() { override fun removeAt(index: Int): Name = Name("q!") }
class Nums : ArrayList<UInt>() { override fun removeAt(index: Int): UInt = 5u }
class Things : HashMap<Anything, Anything>()
class MaybeMap : HashMap<Name?, Name?>()
class MaybeCounts : LinkedHashMap<Count?, Count?>()
class Plain : ArrayList<Name>()
class PlainU : ArrayList<UInt>()
class USet : HashSet<ULong>()
class NSet : HashSet<Name?>()
class AMap : AbstractMap<Name, UInt>() { override val entries: Set<Map.Entry<Name, UInt>> get() = mapOf(Name("a") to 1u).entries }
fun <K, V> look(m: Map<K, V>, k: K): V? = m[k]
fun box(): String {
    val m = NameMap(); m[Name("a")] = Name("b")
    if (look(m, Name("a"))?.text != "b" || m[Name("c")] != null || !m.containsKey(Name("a")) || !m.containsValue(Name("b"))) return "NameMap"
    if (m.remove(Name("a"))?.text != "b") return "remove"
    val c = CountMap(); c[Count(1)] = 2u
    if (look(c, Count(1)) != 2u || c[Count(1)] != 2u || !c.containsValue(2u) || c.remove(Count(1)) != 2u) return "CountMap"
    val n = NameToCount(); n[Name("x")] = Count(7)
    if (n[Name("x")]?.value != 7 || look(n, Name("x"))?.value != 7) return "NameToCount"
    val w = Words(); w.add(Name("q")); if (!w.contains(Name("q")) || (w as MutableList<Name>).removeAt(0).text != "q!") return "Words"
    val u = Nums(); u.add(4u); if (u.indexOf(4u) != 0 || (u as MutableList<UInt>).removeAt(0) != 5u) return "Nums"
    val p = Plain(); p.add(Name("q")); if ((p as MutableList<Name>).removeAt(0).text != "q" || p.contains(Name("q"))) return "Plain"
    val pu = PlainU(); pu.add(4u); if (pu.removeAt(0) != 4u || pu.contains(4u) || pu.remove(4u)) return "PlainU"
    val s = USet(); s.add(4uL); if (4uL !in s || !s.remove(4uL)) return "USet"
    val t = NSet(); t.add(null); if (null !in t || !t.remove(null) || t.contains(Name("x"))) return "NSet"
    val a = AMap(); if (a[Name("a")] != 1u || !a.containsKey(Name("a")) || !a.containsValue(1u) || a.containsKey(Name("b"))) return "AMap"
    if (Things().size != 0 || !Things().isEmpty()) return "Things"
    val o = MaybeMap(); o[null] = Name("n"); o[Name("m")] = null
    if (o[null]?.text != "n" || !o.containsValue(null) || !o.containsKey(Name("m")) || o.remove(null)?.text != "n") return "MaybeMap"
    val e = MaybeCounts(); e[null] = Count(3); e[Count(1)] = null
    if (e[null]?.value != 3 || !e.containsValue(null) || !e.containsKey(Count(1)) || e.getOrDefault(Count(9), Count(8))?.value != 8) return "MaybeCounts"
    return "OK"
}
"#;
    common::expect_box_same_as_kotlinc(source, "Main");
    let classes = common::classes_against_kotlinc_module(&[("Main.kt", source)]);
    assert_eq!(
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>()
    );
    for (class, reference) in &classes.reference {
        let ours = &classes.krusty[class];
        assert!(
            reference == ours,
            "{}",
            common::exact_class_difference(class, reference, ours)
        );
    }
}
