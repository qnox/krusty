// WITH_STDLIB

fun pair(text: String): Pair<String, Int>? = if (text.isEmpty()) null else text to text.length

fun keyOf(text: String): String? = pair(text)?.let { (key, _) -> key }

fun lengthOf(text: String): Int? = pair(text)?.let { (_, length) -> length + 1 }

fun box(): String {
    if (keyOf("ab") != "ab") return "key ${keyOf("ab")}"
    if (lengthOf("ab") != 3) return "length ${lengthOf("ab")}"
    if (keyOf("") != null || lengthOf("") != null) return "empty"
    return "OK"
}
