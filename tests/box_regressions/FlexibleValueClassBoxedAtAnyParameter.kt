// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the values come from Java APIs (`java.util.Optional`, `String.format`,
// `Objects.hash`), and a Java value reaches Kotlin as a flexible type, which only the JVM has.

@JvmInline
value class Id(val value: String)

fun put(m: MutableMap<String, Any>): Int = java.util.Optional.of(Id("a")).map { m.put("k", it); 1 }.get()

fun formatted(): String = java.util.Optional.of(Id("a")).map { java.lang.String.format("%s-%s", "x", it) }.get()

fun hashed(): Int = java.util.Optional.of(Id("a")).map { java.util.Objects.hash("x", it) }.get()

fun listed(l: MutableList<Any>): Boolean = java.util.Optional.of(Id("a")).map { l.add(it) }.get()

fun box(): String {
    val m = HashMap<String, Any>()
    if (put(m) != 1 || m["k"] != Id("a")) return "put"
    if (formatted() != "x-Id(value=a)") return "formatted"
    if (hashed() == 0) return "hashed"
    val l = ArrayList<Any>()
    if (!listed(l) || l[0] != Id("a")) return "listed"
    return "OK"
}
