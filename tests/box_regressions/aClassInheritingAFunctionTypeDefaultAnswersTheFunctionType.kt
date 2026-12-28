// A class inheriting an interface's default `invoke` answers a call through the function type that
// default overrides, as do a subclass, a subclass overriding it and an object expression, also
// where another file declares the interface.

// FILE: dual.kt
interface Dual : () -> String, (Int) -> String {
    override fun invoke() = "zero"
}

// FILE: main.kt
open class Both : Dual {
    override fun invoke(value: Int) = "one"
}

class Sub : Both()

class Replaced : Both() {
    override fun invoke() = "two"
}

fun none(create: () -> String) = create()

fun take(create: (Int) -> String) = create(0)

fun box(): String {
    if (none(Both()) != "zero") return "own"
    if (take(Both()) != "one") return "one"
    if (none(Sub()) != "zero") return "sub"
    if (none(Replaced()) != "two") return "replaced"
    val anonymous = object : Dual {
        override fun invoke(value: Int) = "anonymous"
    }
    if (none(anonymous) != "zero") return "object"
    if (take(anonymous) != "anonymous") return "object one"
    return "OK"
}
