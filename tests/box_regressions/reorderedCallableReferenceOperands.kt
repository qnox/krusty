class Probe(val member: String)
val top = "top"
fun function(): String = top
var n = 0
fun next(): Int { n += 1; return n }
fun take(first: Int, second: Any?): Int = first

fun memberRef(): Int = take(second = Probe::member, first = next())
fun propertyRef(): Int = take(second = ::top, first = next())
fun functionRef(): Int = take(second = ::function, first = next())
fun constructorRef(): Int = take(second = ::Probe, first = next())
fun classLiteral(): Int = take(second = Probe::class, first = next())
fun lambda(): Int = take(second = { "ok" }, first = next())

fun box(): String {
    n = 0
    val results = listOf(memberRef(), propertyRef(), functionRef(), constructorRef(), classLiteral(), lambda())
    return if (results == listOf(1, 2, 3, 4, 5, 6) && n == 6) "OK" else "unexpected calls: " + results
}
