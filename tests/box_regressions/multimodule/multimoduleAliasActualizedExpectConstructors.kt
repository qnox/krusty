// MODULE: common
// FILE: common.kt
package p

expect open class PublicName(value: String) {
    constructor(a: Int, b: Int)
    val value: String
}

fun direct() = PublicName("O").value
fun viaReference(): String {
    val make: (String) -> PublicName = ::PublicName
    return make("K").value
}

class Derived : PublicName {
    constructor(value: String) : super(value)
    constructor(a: Int) : this(a.toString())
}

open class DefaultBase(val value: String = "base")
typealias DefaultParent = DefaultBase
class DefaultDerived : DefaultParent()

// MODULE: main()()(common)
// FILE: main.kt
package p

open class Impl(val value: String) {
    constructor(a: Int, b: Int) : this("${a + b}")
}

actual typealias PublicName = Impl

fun box(): String {
    if (DefaultDerived().value != "base") return "fail default superclass"
    if (PublicName(1, 2).value != "3") return "fail pair"
    if (Derived(7).value != "7") return "fail this delegation"
    val result = direct() + viaReference()
    return if (result == "OK") "OK" else "fail $result"
}
