// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS

interface Base {
    fun Int.extFun(x: String): String
    var Int.extProp: String
    var String.extProp: String
}

class BaseImpl : Base {
    private var intState = ""
    private var strState = ""

    override fun Int.extFun(x: String): String = "$this:$x"

    override var Int.extProp: String
        get() = "$this:$intState"
        set(value) {
            intState = "$this=$value"
        }

    override var String.extProp: String
        get() = "$this:$strState"
        set(value) {
            strState = "$this=$value"
        }
}

class Derived(impl: BaseImpl) : Base by impl

OPTIONAL_JVM_INLINE_ANNOTATION
value class Boxed(val v: String)

interface GenericExt<T> {
    fun T.combine(s: String): String
}

object GenericExtImpl : GenericExt<Boxed> {
    override fun Boxed.combine(s: String): String = v + s
}

class GenericDerived : GenericExt<Boxed> by GenericExtImpl

fun box(): String {
    val d = Derived(BaseImpl())
    with(d) {
        if (7.extFun("a") != "7:a") return "fail1"
        3.extProp = "i"
        "s".extProp = "j"
        if (4.extProp != "4:3=i") return "fail2"
        if ("t".extProp != "t:s=j") return "fail3"
    }
    val g: GenericExt<Boxed> = GenericDerived()
    with(g) {
        if (Boxed("O").combine("K") != "OK") return "fail4"
    }
    return "OK"
}
