interface A {
    fun a(): String
}

interface B {
    fun b(): String
}

class Both : A, B {
    override fun a(): String = "a"
    override fun b(): String = "b"
}

fun A.test(): String {
    if (this !is B) return "not B"
    return with(Unit) { a() + b() }
}

fun box(): String {
    val both = Both()
    if (both.test() != "ab") return "fail both: ${both.test()}"
    val onlyA = object : A {
        override fun a(): String = "a"
    }
    if (onlyA.test() != "not B") return "fail onlyA: ${onlyA.test()}"
    return "OK"
}
