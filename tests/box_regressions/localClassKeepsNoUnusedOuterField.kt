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

fun box(): String {
    val joined = Holder("O").join("K")
    return if (joined == "OKOK") "OK" else joined
}
