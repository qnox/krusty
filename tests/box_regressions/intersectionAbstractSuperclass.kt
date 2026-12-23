abstract class AbsBaseObj {
    abstract fun qux(): Any
}

interface ISubCS {
    fun qux(): CharSequence
}

abstract class AbsMix1 : AbsBaseObj(), ISubCS

abstract class AbsMix2 : ISubCS, AbsBaseObj()

class Concrete1 : AbsMix1() {
    override fun qux(): String = "1"
}

class Concrete2 : AbsMix2() {
    override fun qux(): String = "2"
}

fun testAbsMix1(x: AbsMix1): CharSequence = x.qux()

fun testAbsMix2(x: AbsMix2): CharSequence = x.qux()

fun box(): String =
    if (testAbsMix1(Concrete1()).toString() + testAbsMix2(Concrete2()).toString() == "12") "OK" else "FAIL"
