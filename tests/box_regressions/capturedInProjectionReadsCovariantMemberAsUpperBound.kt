// Reading a covariant member through an `in` projection exposes the capture's upper bound:
// `Holder<in String>.items` is `List<Any?>`, and a declaration inferred from it signs that type.
class Holder<T>(val items: List<T>)

fun items(h: Holder<in String>) = h.items

val shared: Holder<in String> = Holder<Any?>(listOf(1, "a"))
val inferred = shared.items

fun box(): String {
    val read: List<Any?> = items(shared)
    return if (read.size == 2 && inferred.size == 2) "OK" else "fail"
}
