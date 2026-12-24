// WITH_STDLIB
// A file that references a property of its own and a property of a dependency declares both
// reference types, and the two must not share a symbol.

class Box(val size: Int)

fun box(): String {
    val own = Box(7)::size
    val dependency = "abc"::length
    val unbound = Box::size
    val unboundDependency = String::length
    if (own.get() != 7) return "fail own ${own.get()}"
    if (dependency.get() != 3) return "fail dependency ${dependency.get()}"
    if (unbound.get(Box(2)) != 2) return "fail unbound ${unbound.get(Box(2))}"
    if (unboundDependency.get("abcd") != 4) return "fail unboundDependency ${unboundDependency.get("abcd")}"
    return "OK"
}
