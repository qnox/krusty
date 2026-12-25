// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

fun untouched(map: java.util.HashMap<String, Int>): Set<String> = run {
    var value = map.keys
    value
}
fun commonlyReassigned(map: java.util.HashMap<String, Int>): Set<String> = run {
    var value = map.keys
    value = java.util.HashMap<String, Int>().keys
    value
}
fun cleared(map: java.util.HashMap<String, Int>): Set<String> = run {
    var value = map.keys
    value = mutableSetOf<String>()
    value
}
fun box(): String {
    val map = java.util.HashMap<String, Int>()
    map["OK"] = 1
    if (untouched(map).single() != "OK") return "untouched"
    if (commonlyReassigned(map).isNotEmpty()) return "reassigned"
    if (cleared(map).isNotEmpty()) return "cleared"
    return "OK"
}
