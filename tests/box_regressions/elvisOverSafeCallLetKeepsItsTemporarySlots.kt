// An elvis over a safe call declares its own temporary after the safe call's receiver
// temporaries and before the selector runs. The fold removes their stores, not their slots, so a
// `let` body and every inline call after it open their locals above all of them while a later
// inline call keeps those slots from being closed up.
class Node(val name: String, val next: Node?)

fun parse(s: String): Set<String> = setOf(s, s + s)
fun mk(flag: Boolean): String? = if (flag) "x" else null
fun mkNode(flag: Boolean): Node? = if (flag) Node("a", Node("b", null)) else null

fun viaLet(r: String?): Int {
    val reserved = r?.let { parse(it) } ?: emptySet()
    listOf("a").forEach { reserved.size }
    return reserved.size
}

fun viaLetCall(flag: Boolean): Int {
    val reserved = mk(flag)?.let { parse(it) } ?: emptySet()
    listOf("a").forEach { reserved.size }
    return reserved.size
}

fun chainLetCall(flag: Boolean): Int {
    val reserved = mkNode(flag)?.next?.let { parse(it.name) } ?: emptySet()
    listOf("a").forEach { reserved.size }
    return reserved.size
}

fun chainLetLocal(n: Node?): Int {
    val reserved = n?.next?.let { parse(it.name) } ?: emptySet()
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
    if (viaLetCall(true) != 2) return "FAIL viaLetCall"
    if (viaLetCall(false) != 0) return "FAIL viaLetCall null"
    if (chainLetCall(true) != 2) return "FAIL chainLetCall"
    if (chainLetCall(false) != 0) return "FAIL chainLetCall null"
    if (chainLetLocal(Node("a", Node("b", null))) != 2) return "FAIL chainLetLocal"
    if (chainLetLocal(Node("a", null)) != 0) return "FAIL chainLetLocal null next"
    if (chainLetLocal(null) != 0) return "FAIL chainLetLocal null"
    if (viaLetScalar("abc") != 3) return "FAIL viaLetScalar"
    if (viaLetScalar(null) != 0) return "FAIL viaLetScalar null"
    if (viaTrim("  q ") != 1) return "FAIL viaTrim"
    if (viaTrim(null) != 0) return "FAIL viaTrim null"
    return "OK"
}
