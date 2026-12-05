interface Base {
    var prop: String
}

interface Base1 : Base

interface Base2 : Base1


class Base2Impl() : Base {
    override var prop: String = ""
        set(value) {
            field = "prop:${value}"
        }
}

class Derived() : Base by Base2Impl()

fun box(): String {
    val d = Derived()
    d.prop = "A"
    return if (d.prop == "prop:A") "OK" else "FAIL: ${d.prop}"
}
