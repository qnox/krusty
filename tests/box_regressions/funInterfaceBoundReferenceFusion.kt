// FIX_KOTLINC_DEFECTS: NativeFusedFunInterfaceReferenceDiffersFromWrappedValue
fun interface Named {
    fun name(): String
}

fun interface Adder {
    fun add(x: Int): Int
}

class C(val v: String) {
    fun m(): String = v
}

fun interface Num {
    fun num(): Int
}

fun num(f: Num): Num = f

fun UInt.twice(): Int = (this + this).toInt()

object O {
    fun m(): String = "o"
}

fun named(f: Named): Named = f
fun adder(f: Adder): Adder = f

fun box(): String {
    val c = C("a")
    val d = C("b")
    val n1 = named(c::m)
    if (n1.name() != "a") return "FAIL invoke ${n1.name()}"
    if (n1 != named(c::m)) return "FAIL same receiver compares unequal"
    if (n1.hashCode() != named(c::m).hashCode()) return "FAIL same receiver hashes differ"
    if (n1 == named(d::m)) return "FAIL different receivers compare equal"
    val five = 5
    val a1 = adder(five::plus)
    if (a1.add(2) != 7) return "FAIL primitive receiver ${a1.add(2)}"
    if (a1 != adder(five::plus)) return "FAIL same primitive receiver compares unequal"
    if (a1 == adder(6::plus)) return "FAIL different primitive receivers compare equal"
    val o1 = named(O::m)
    if (o1.name() != "o") return "FAIL object receiver ${o1.name()}"
    if (o1 != named(O::m)) return "FAIL same object receiver compares unequal"
    val u = 7u
    val fused = num(u::twice)
    if (fused.num() != 14) return "FAIL unsigned receiver ${fused.num()}"
    val stored = u::twice
    val converted: Num = num(stored)
    if (fused != converted) return "FAIL fused unsigned receiver differs from a stored reference"
    if (fused.hashCode() != converted.hashCode()) return "FAIL fused unsigned receiver hashes differ"
    val fusedHash = num(u::hashCode)
    if (fusedHash.num() != 7) return "FAIL unsigned hashCode ${fusedHash.num()}"
    val storedHash = u::hashCode
    val convertedHash: Num = num(storedHash)
    if (fusedHash != convertedHash) return "FAIL fused unsigned hashCode differs from a stored reference"
    if (fusedHash.hashCode() != convertedHash.hashCode()) return "FAIL fused unsigned hashCode hashes differ"
    return "OK"
}
