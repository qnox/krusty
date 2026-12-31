// A class that delegates a function type forwards its `invoke`, whatever the function type's
// parameters, suspension or number: the delegation implements the function classifier's `invoke`.
@JvmInline
value class Id(val value: Int)

class Plain(f: (Int) -> Int) : (Int) -> Int by f

class Boxed(f: (Id) -> UInt) : (Id) -> UInt by f

class Both(f: () -> String, g: (String) -> String) : () -> String by f, (String) -> String by g

class Overriding(f: (Int) -> Int) : (Int) -> Int by f {
    override fun invoke(p1: Int): Int = p1 + 100
}

class Waiting(f: suspend (Int) -> Int) : suspend (Int) -> Int by f

fun local(f: (Int) -> Int): Int {
    class Local(g: (Int) -> Int) : (Int) -> Int by g
    return Local(f)(3)
}

fun anonymous(f: (Int) -> Int): (Int) -> Int = object : (Int) -> Int by f {}

fun anonymousOverriding(f: (Int) -> Int): (Int) -> Int = object : (Int) -> Int by f {
    override fun invoke(p1: Int): Int = f(p1) * 2
}

fun box(): String {
    if (Plain { it + 1 }(1) != 2) return "Plain"
    if (Boxed { UInt.MAX_VALUE }(Id(1)) != UInt.MAX_VALUE) return "Boxed"
    val both = Both({ "a" }, { it + "b" })
    if (both() != "a" || both("x") != "xb") return "Both"
    if (Overriding { 0 }(1) != 101) return "Overriding"
    if (local { it * 7 } != 21) return "Local"
    if (anonymous { it - 1 }(5) != 4) return "Anonymous"
    if (anonymousOverriding { it + 1 }(5) != 12) return "AnonymousOverriding"
    return "OK"
}
