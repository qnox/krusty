// A local class whose own code alone reads the enclosing instance, its initializers' lambdas
// included, takes it as a constructor parameter and keeps no field for it.
class Holder(val prefix: String) {
    fun join(suffix: String): String {
        class Joined {
            val direct = prefix + suffix
            val deferred = lazy { prefix + suffix }.value
        }

        val joined = Joined()
        return joined.direct + joined.deferred
    }
}

class OuterInt(val x: Int) {
    fun read(): Int {
        class Local {
            val y = x
        }
        return Local().y
    }
}

fun box(): String {
    if (OuterInt(42).read() != 42) return "fail int"
    val joined = Holder("O").join("K")
    return if (joined == "OKOK") "OK" else joined
}
