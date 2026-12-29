interface I {
    fun foo(): String?
}

inline fun <reified T> a(): I = object : I {
    override fun foo(): String? = T::class.simpleName
}

class C {
    fun name(): String? = C::class.simpleName
}

fun box(): String {
    val r = a<C>().foo()
    return if (r == "C" && C().name() == "C") "OK" else "fail: $r"
}
