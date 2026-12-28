// A `A?::name` qualifier offers only what accepts `null`: an extension over `A?`, never a member.
class Holder {
    fun twice(): Int = 2
}

fun Holder?.twice(): Int = 3

fun box(): String {
    val plus = String?::plus
    if (plus(null, 1) != "null1") return plus(null, 1)
    val twice = Holder?::twice
    if (twice(null) != 3 || twice(Holder()) != 3) return "twice"
    val hash = Holder?::hashCode
    if (hash(null) != 0) return "hash"
    return "OK"
}
