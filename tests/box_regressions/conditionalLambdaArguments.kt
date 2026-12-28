// A lambda that is the value of a conditional argument is typed by the parameter the argument
// reaches, after the other arguments fixed the callee's type variables.
class Box<T>(val x: T, val b: T.() -> String) {
    fun go() = b(x)
}

class Member {
    fun <T> ext(x: T, b: T.() -> String) = x.b()

    fun plain(b: String.() -> String) = "m".b()
}

open class Base(val b: String.() -> String)

class Derived(c: Boolean) : Base(if (c) { { length.toString() } } else { { "" } })

open class AnyBase(val value: Any)

class AnyDerived(c: Boolean) : AnyBase(if (c) { { 1 } } else { { 2 } })

class PlainDerived : AnyBase({ 3 })

fun <T> ext(x: T, b: T.() -> String) = x.b()

fun <T> reversed(b: T.() -> String, x: T) = x.b()

fun <T> Int.extended(x: T, b: T.() -> String) = x.b()

fun <T, R> map(x: T, f: (T) -> R) = f(x)

fun <T> List<T>.first(f: (T) -> Int) = f(this[0])

fun ifBranches(c: Boolean) = ext("x", if (c) { { length.toString() } } else { { "" } })

fun whenBranches(c: Int) = ext("x", when (c) { 1 -> { { length.toString() } }; else -> { { this } } })

fun tryBody() = ext("xy", try { { length.toString() } } finally { })

fun elvis(s: (String.() -> String)?) = ext("xyz", s ?: { length.toString() })

fun later(c: Boolean) = reversed(if (c) { { length.toString() } } else { { "" } }, "xy")

fun openResult(c: Boolean) = map("ab", if (c) { { it.length } } else { { 0 } })

fun member(c: Boolean) = Member().ext("x", if (c) { { length.toString() } } else { { "" } })

fun plainMember(c: Boolean) = Member().plain(if (c) { { length.toString() } } else { { "" } })

fun extension(c: Boolean) = 1.extended("xy", if (c) { { length.toString() } } else { { "" } })

fun genericExtension(c: Boolean) = listOf("abc").first(if (c) { { it.length } } else { { 0 } })

fun constructor(c: Boolean) = Box("x", if (c) { { length.toString() } } else { { "" } }).go()

fun functionValue(c: Boolean, f: ((String.() -> String)) -> String) =
    f(if (c) { { length.toString() } } else { { "" } })

fun box(): String {
    val results = listOf(
        ifBranches(true),
        whenBranches(1),
        tryBody(),
        elvis(null),
        later(true),
        openResult(true).toString(),
        member(true),
        plainMember(true),
        extension(true),
        genericExtension(true).toString(),
        constructor(true),
        functionValue(true) { it("abcd") },
        Derived(true).b("abcde"),
        (AnyDerived(true).value as () -> Int)(),
        (PlainDerived().value as () -> Int)(),
    ).joinToString("")
    return if (results == "112322112314513") "OK" else results
}
