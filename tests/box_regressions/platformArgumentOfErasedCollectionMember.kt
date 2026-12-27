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

fun box(): String {
    val results = listOf(lookups(), collections(), guarded())
    return if (results.all { it == "OK" }) "OK" else results.joinToString()
}
