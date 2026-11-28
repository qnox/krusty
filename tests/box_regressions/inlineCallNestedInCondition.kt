// A lambda inlined into a condition is generated outside that condition: a call nested in its body
// does not write the caller's line again for the jump, and the outer call's own `nop` follows.
class Box(val value: Int)

fun nestedInCondition(box: Box): String {
    if (with(10) { with(20L) { box.value } } != 55) return "mismatch"
    return "OK"
}

fun singleInCondition(box: Box): String {
    if (with(10) { box.value } != 55) return "mismatch"
    return "OK"
}

fun box(): String {
    if (nestedInCondition(Box(55)) != "OK") return "nested"
    if (nestedInCondition(Box(1)) != "mismatch") return "nested mismatch"
    if (singleInCondition(Box(55)) != "OK") return "single"
    return "OK"
}
