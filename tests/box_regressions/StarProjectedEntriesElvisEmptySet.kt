// WITH_STDLIB
fun entriesOf(config: Map<String, Any?>): Int {
    val labels = (config["Labels"] as? Map<*, *>)?.entries ?: emptySet()
    var n = 0
    for ((k, v) in labels) n += "$k=$v".length
    return n
}

fun box(): String {
    val withLabels = entriesOf(mapOf("Labels" to mapOf("a" to "b")))
    val without = entriesOf(mapOf("Image" to "i"))
    return if (withLabels == 3 && without == 0) "OK" else "withLabels=$withLabels without=$without"
}
