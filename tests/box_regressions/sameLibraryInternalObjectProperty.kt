package fixture

internal object Holder {
    var hook: ((Int) -> Int)? = null
    var calls = 0
}

fun arm(next: (Int) -> Int) {
    Holder.hook = next
}

fun run(value: Int): Int {
    val hook = Holder.hook ?: return -1
    val result = hook(value) + Holder.calls
    Holder.calls = Holder.calls + 1
    return result
}

fun box(): String {
    if (run(1) != -1) return "unarmed"
    arm { it + 1 }
    if (run(1) != 2) return "armed"
    if (run(5) != 7) return "counted"
    return "OK"
}
