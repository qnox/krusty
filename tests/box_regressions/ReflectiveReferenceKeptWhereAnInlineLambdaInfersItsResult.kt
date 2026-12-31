fun len(s: String): Int = s.length
suspend fun slen(s: String): Int = s.length

class Holder(val size: Int) {
    fun twice(n: Int): Int = n * 2
}

val holder = Holder(3)

inline fun <R> inlined(block: () -> R): R = block()

val function: (String) -> Int = run { ::len }
val suspendFunction: suspend (String) -> Int = run { ::slen }
val property: () -> Int = run { holder::size }
val member: (Int) -> Int = run { holder::twice }
val unbound: (Holder) -> Int = run { Holder::size }
val viaInline: (String) -> Int = inlined { ::len }

val explicitArgument: (String) -> Int = run<(String) -> Int> { ::len }
val direct: (String) -> Int = ::len
val parenthesized: (String) -> Int = (::len)
val inferred = run { ::len }

fun box(): String {
    val values = listOf<Any>(
        function, suspendFunction, property, member, unbound, viaInline, explicitArgument, direct,
        parenthesized, inferred,
    )
    if (values.size != 10) return "fail: ${values.size}"
    if (function("abc") != 3) return "fail: function"
    if (property() != 3) return "fail: property"
    if (member(4) != 8) return "fail: member"
    if (unbound(holder) != 3) return "fail: unbound"
    if (viaInline("ab") != 2 || explicitArgument("a") != 1 || direct("abcd") != 4) return "fail: calls"
    if (parenthesized("a") != 1 || inferred("ab") != 2) return "fail: more calls"
    return "OK"
}
