//! A type-safe collection member answers for an argument of the wrong type itself, so kotlinc
//! writes no implicit not-null cast on it: `list.contains(java())` passes a `null` on. This holds
//! for a source override too. `Map.remove(key, value)` checks two arguments and keeps both casts.

use super::common;

const SOURCE: &str = "\
class Names : Set<String> {\n\
    override val size = 0\n\
    override fun isEmpty() = true\n\
    override fun iterator() = emptyList<String>().iterator()\n\
    override fun containsAll(elements: Collection<String>) = false\n\
    override fun contains(element: String) = true\n\
}\n\
\n\
fun j(): String = System.getProperty(\"java.version\")\n\
fun v() = System.getProperty(\"java.version\")\n\
\n\
fun has(c: Collection<String>) = c.contains(v())\n\
fun within(c: Set<String>) = v() in c\n\
fun safe(c: Set<String>?) = c?.contains(v())\n\
fun first(c: List<String>) = c.indexOf(v())\n\
fun last(c: List<String>) = c.lastIndexOf(v())\n\
fun read(m: Map<String, String>) = m[v()]\n\
fun get(m: Map<String, String>) = m.get(v())\n\
fun key(m: Map<String, String>) = m.containsKey(v())\n\
fun value(m: Map<String, String>) = m.containsValue(v())\n\
fun remove(c: MutableCollection<String>) = c.remove(v())\n\
fun removeKey(m: MutableMap<String, String>) = m.remove(v())\n\
fun removeEntry(m: MutableMap<String, String>) = m.remove(v(), v())\n\
fun add(c: MutableList<String>) = c.add(v())\n\
fun own(c: Names) = c.contains(v())\n\
";

#[test]
fn a_type_safe_collection_member_takes_a_java_value_unchecked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "BarrierArgumentCheck",
        SOURCE,
        "BarrierArgumentCheckKt",
    );
}

/// A type-safe declaration is inherited: a class member has the role of the builtin declaration
/// it overrides, whether a Java class, a compiled Kotlin class or a source class reaches it.
const LIBRARY: &str = "\
package dep\n\
\n\
open class Names : Set<String> {\n\
\x20   override val size = 0\n\
\x20   override fun isEmpty() = true\n\
\x20   override fun iterator() = emptyList<String>().iterator()\n\
\x20   override fun containsAll(elements: Collection<String>) = false\n\
\x20   override fun contains(element: String) = true\n\
}\n\
class Base : AbstractList<String>() {\n\
\x20   override val size = 0\n\
\x20   override fun get(index: Int) = \"\"\n\
}\n\
";

const INHERITED: &str = "\
import dep.*\n\
\n\
fun j() = System.getProperty(\"java.version\")\n\
fun lib(n: Names) = n.contains(j())\n\
fun base(b: Base) = b.contains(j())\n\
fun baseIndex(b: Base) = b.indexOf(j())\n\
fun tree(m: java.util.TreeMap<String, String>): String? = m[j()]\n\
fun treeKey(m: java.util.TreeMap<String, String>) = m.containsKey(j())\n\
fun alist(a: ArrayList<String>) = a.indexOf(j())\n\
fun hset(a: java.util.HashSet<String>) = a.contains(j())\n\
fun deque(a: java.util.ArrayDeque<String>) = a.remove(j())\n\
fun chm(a: java.util.concurrent.ConcurrentHashMap<String, String>): String? = a.get(j())\n\
fun chm2(a: java.util.concurrent.ConcurrentHashMap<String, String>) = a.contains(j())\n\
class Mine : AbstractList<String>() {\n\
\x20   override val size = 0\n\
\x20   override fun get(index: Int) = \"\"\n\
}\n\
fun mine(b: Mine) = b.contains(j())\n\
class Over : java.util.ArrayList<String>() {\n\
\x20   override fun contains(element: String) = true\n\
}\n\
fun over(b: Over) = b.contains(j())\n\
";

#[test]
fn an_inherited_type_safe_member_takes_a_java_value_unchecked_like_kotlinc() {
    let Some(library) = common::kotlinc_library(LIBRARY) else {
        return;
    };
    common::assert_class_code_matches_kotlinc_jdk_cp(
        "InheritedBarrierArgumentCheck",
        INHERITED,
        "InheritedBarrierArgumentCheckKt",
        &[library],
    );
}
