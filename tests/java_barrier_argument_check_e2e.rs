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
