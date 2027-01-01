sealed class Value

class Text(val text: String) : Value()

class Mapping(private val entries: Map<String, Value>) : Value() {
    operator fun get(key: String): Value? = entries[key]
}

class Holder(val label: String?)

fun pick(first: Holder?, second: Holder?, third: Holder?): String? =
    first?.label
        ?: second?.label
        ?: third?.label

fun nameOf(
    data: Mapping,
    fallback: String,
): String =
    (data["name"] as? Text)?.text
        ?: (data["notes"] as? Text)?.text
        ?: fallback

fun box(): String {
    if (pick(null, Holder("b"), Holder("c")) != "b") return "fail second"
    if (pick(null, Holder(null), Holder("c")) != "c") return "fail third"
    if (pick(Holder("a"), null, null) != "a") return "fail first"
    if (nameOf(Mapping(mapOf("name" to Text("n"))), "f") != "n") return "fail name"
    if (nameOf(Mapping(mapOf("notes" to Text("o"))), "f") != "o") return "fail notes"
    if (nameOf(Mapping(emptyMap()), "f") != "f") return "fail fallback"
    return "OK"
}
