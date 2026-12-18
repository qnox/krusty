val Unit.foo: Boolean
    get() = true

val Nothing.bar: Boolean
    get() = true

fun Nothing.nothingFun(): Boolean = true

class A
val A?.baz: Boolean
    get() = true

class Holder {
    val Unit.member: String
        get() = "member"

    fun read(): String = Unit.member
}

fun box(): String {
    if (!{ }().foo) return "FAIL unit receiver"
    if (null?.bar != null) return "FAIL nothing receiver"
    if (null?.nothingFun() != null) return "FAIL nothing receiver function"
    if (!null.baz) return "FAIL nullable receiver"
    if (Holder().read() != "member") return "FAIL member extension"
    return "OK"
}
