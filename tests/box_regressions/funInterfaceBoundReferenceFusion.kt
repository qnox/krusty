fun interface Named {
    fun name(): String
}

fun interface Adder {
    fun add(x: Int): Int
}

class C(val v: String) {
    fun m(): String = v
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
    return "OK"
}
