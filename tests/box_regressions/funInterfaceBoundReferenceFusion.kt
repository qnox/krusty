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

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)

fun Z.twice(): Int = x + x

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

fun S.id(): String = s

fun S?.label(): String = this?.s ?: "null"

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
    val z = Z(4)
    val fusedZ = num(z::twice)
    if (fusedZ.num() != 8) return "FAIL value Z receiver ${fusedZ.num()}"
    val storedZ = z::twice
    val convertedZ: Num = num(storedZ)
    if (fusedZ != convertedZ) return "FAIL fused Z differs from a stored reference"
    if (fusedZ.hashCode() != convertedZ.hashCode()) return "FAIL fused Z hashes differ"
    if (fusedZ == num(Z(5)::twice)) return "FAIL different Z receivers compare equal"
    val s = S("hi")
    val fusedS = named(s::id)
    if (fusedS.name() != "hi") return "FAIL value S receiver ${fusedS.name()}"
    val storedS = s::id
    val convertedS: Named = named(storedS)
    if (fusedS != convertedS) return "FAIL fused S differs from a stored reference"
    if (fusedS.hashCode() != convertedS.hashCode()) return "FAIL fused S hashes differ"
    val sNull: S? = null
    val fusedSNull = named(sNull::label)
    if (fusedSNull.name() != "null") return "FAIL nullable value S receiver ${fusedSNull.name()}"
    val storedSNull = sNull::label
    val convertedSNull: Named = named(storedSNull)
    if (fusedSNull != convertedSNull) return "FAIL fused nullable S differs from a stored reference"
    if (fusedSNull.hashCode() != convertedSNull.hashCode()) return "FAIL fused nullable S hashes differ"
    val r = Result.success(1)
    val fusedR = num(r::hashCode)
    if (fusedR.num() != r.hashCode()) return "FAIL Result hashCode ${fusedR.num()}"
    val storedR = r::hashCode
    val convertedR: Num = num(storedR)
    if (fusedR != convertedR) return "FAIL fused Result hashCode differs from a stored reference"
    if (fusedR.hashCode() != convertedR.hashCode()) return "FAIL fused Result hashCode hashes differ"
    return "OK"
}
