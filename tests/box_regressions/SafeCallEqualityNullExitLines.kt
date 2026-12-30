class Definition(val properties: Map<String, Int>?)

fun resolve(name: String): Definition? = if (name.isEmpty()) null else Definition(mapOf("links" to 1))

// A primitive comparison folds into the safe call's guard and the null branch answers `false`.
// kotlinc marks the line of the safe call's own `null` and leaves a `nop` there, then writes the
// answer on the line the whole expression starts on.
fun single(text: String?): Boolean =
    text
        ?.isEmpty() == true

fun chained(text: String?): Boolean =
    text
        ?.trim()
        ?.isEmpty() == true

fun negated(text: String?): Boolean =
    text
        ?.trim()
        ?.isEmpty() != true

fun lookup(name: String?): Boolean =
    name
        ?.let { resolve(it) }
        ?.properties
        ?.containsKey("links") == true

// A declaration storing the answer writes the chain's first selector line ahead of its own.
fun stored(name: String?): Boolean {
    val found =
        name
            ?.let { resolve(it) }
            ?.properties
            ?.containsKey("links") == true
    return found
}

fun storedSingle(text: String?): Boolean {
    val empty = text
        ?.isEmpty() == true
    return empty
}

fun box(): String {
    if (single(null) || !single("") || single("a")) return "fail single"
    if (chained(null) || !chained(" ") || chained("a")) return "fail chained"
    if (!negated(null) || negated(" ") || !negated("a")) return "fail negated"
    if (lookup(null) || lookup("") || !lookup("x")) return "fail lookup"
    if (stored(null) || stored("") || !stored("x")) return "fail stored"
    if (storedSingle(null) || !storedSingle("") || storedSingle("a")) return "fail storedSingle"
    return "OK"
}
