fun interface Num {
    fun num(): Int
}

fun num(f: Num) = f

fun box(): String {
    val u = 7u
    val fusedA = num(u::hashCode)
    val fusedB = num(u::hashCode)
    val stored = u::hashCode
    val wrappedA: Num = num(stored)
    val wrappedB: Num = num(stored)
    return "fused/stored " + (fusedA == wrappedA) +
        ", fused/fused " + (fusedA == fusedB) +
        ", stored/stored " + (wrappedA == wrappedB)
}
