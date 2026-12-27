// An elvis over a safe call declares its own temporary before the safe call's receiver temporary.
// The fold removes their stores, not their slots, so a `let` body and every inline call after it
// open their locals above both while a later inline call keeps those slots from being closed up.
fun parse(s: String): Set<String> = setOf(s, s + s)

fun viaLet(r: String?): Int {
    val reserved = r?.let { parse(it) } ?: emptySet()
    listOf("a").forEach { reserved.size }
    return reserved.size
}

fun viaLetScalar(r: String?): Int {
    val length = r?.let { it.length } ?: 0
    listOf("a").forEach { length + 1 }
    return length
}

fun viaTrim(r: String?): Int {
    val trimmed = r?.trim() ?: ""
    listOf("a").forEach { trimmed.length }
    return trimmed.length
}

fun box(): String {
    if (viaLet("x") != 2) return "FAIL viaLet"
    if (viaLet(null) != 0) return "FAIL viaLet null"
    if (viaLetScalar("abc") != 3) return "FAIL viaLetScalar"
    if (viaLetScalar(null) != 0) return "FAIL viaLetScalar null"
    if (viaTrim("  q ") != 1) return "FAIL viaTrim"
    if (viaTrim(null) != 0) return "FAIL viaTrim null"
    return "OK"
}
