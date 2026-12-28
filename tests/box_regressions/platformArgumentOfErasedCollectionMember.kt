// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java method returns the platform value, and the erased `Object` parameters are the JVM collection signatures.
// FILE: Source.java
public class Source {
    public static String missing() { return null; }
    public static String present() { return "p"; }
}

// FILE: main.kt
fun lookups(): String {
    val map = HashMap<String?, Int>()
    map[null] = 1
    val values: Map<String, Int> = map as Map<String, Int>
    if (values[Source.missing()] != 1) return "get"
    if (!values.containsKey(Source.missing())) return "containsKey"
    val raw = HashMap<String?, String?>()
    raw[null] = null
    val names = raw as Map<String, String>
    if (!names.containsValue(Source.missing())) return "containsValue"
    if ((map as MutableMap<String, Int>).remove(Source.missing()) != 1) return "remove"
    return "OK"
}

fun collections(): String {
    val list = ArrayList<String?>()
    list.add(null)
    list.add("p")
    val strings = list as MutableList<String>
    if (!strings.contains(Source.missing())) return "contains"
    if (strings.indexOf(Source.missing()) != 0) return "indexOf"
    if (strings.lastIndexOf(Source.present()) != 1) return "lastIndexOf"
    if (!strings.remove(Source.missing())) return "remove element"
    return "OK"
}

fun guarded(): String {
    val map: MutableMap<String, Int> = HashMap()
    try {
        map.getOrDefault(Source.missing(), 0)
        return "getOrDefault"
    } catch (e: NullPointerException) {
    }
    try {
        map.put(Source.missing(), 1)
        return "put"
    } catch (e: NullPointerException) {
    }
    try {
        val list: MutableList<String> = ArrayList()
        list.add(Source.missing())
        return "add"
    } catch (e: NullPointerException) {
    }
    return "OK"
}

class Names : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> get() = emptySet()
}

class Delegating(private val list: ArrayList<String>) : Collection<String> by list {
    override fun contains(element: String) = true
}

fun overrides(): String {
    val hash = HashMap<String, String>()
    if (hash[Source.missing()] != null || hash.get(Source.missing()) != null) return "HashMap get"
    if (hash.containsValue(Source.missing())) return "HashMap containsValue"
    if (hash.remove(Source.missing()) != null) return "HashMap remove"
    val list = ArrayList<String>()
    if (list.contains(Source.missing()) || list.indexOf(Source.missing()) != -1) return "ArrayList"
    if (list.remove(Source.missing())) return "ArrayList remove"
    val concurrent = java.util.concurrent.ConcurrentHashMap<String, String>()
    try {
        concurrent[Source.missing()]
        return "ConcurrentHashMap get"
    } catch (e: NullPointerException) {
    }
    if (Names()[Source.missing()] != null || Names().containsKey(Source.missing())) return "AbstractMap"
    if (Delegating(list).contains(Source.missing())) return "Delegating"
    return "OK"
}

fun resolveOnce(file: java.io.File, inProgress: MutableSet<String>, resolved: MutableMap<String, Map<String, Any?>>): Map<String, Any?> {
    val canonical = file.canonicalPath
    resolved[canonical]?.let { return it }
    inProgress.add(canonical)
    return emptyMap()
}

fun canonicalLookups(): String {
    val file = java.io.File("platform-argument.txt")
    val resolved = HashMap<String, Map<String, Any?>>()
    val seen = HashSet<String>()
    resolveOnce(file, seen, resolved)
    resolved[file.canonicalPath] = mapOf("k" to 1)
    if (resolveOnce(file, seen, resolved)["k"] != 1) return "resolved"
    if (resolved.get(file.canonicalPath) == null) return "get"
    return if (seen.size == 1) "OK" else "seen"
}

fun box(): String {
    val results = listOf(lookups(), collections(), guarded(), overrides(), canonicalLookups())
    return if (results.all { it == "OK" }) "OK" else results.joinToString()
}
