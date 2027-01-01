class C {
    val n = 1

    fun alone() = { n }()

    fun nested() = { val inner = { n }; inner }()

    fun kept() = { val inner = { n }; inner() }
}

class D {
    val n = 1

    fun lazyLocal() = { val t by lazy { n }; t }()
}

fun box(): String {
    val c = C()
    return if (c.alone() + c.nested()() + c.kept()() + D().lazyLocal() == 4) "OK" else "fail"
}
