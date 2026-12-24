
class Bucket<A> {
    var seen: Int = 0
    fun put(value: A) { seen++ }
    fun many(prefix: String = "x", vararg values: A, after: Int = 1): Int =
        prefix.length + values.size + after
    fun <A> shadow(value: A): A = value
}
fun check(value: Bucket<Number>, input: Bucket<in Int>): Int {
    value.put(1)
    input.put(2)
    return value.many(values = arrayOf<Number>(1, 2), after = 3) +
        input.many("y", 3, 4, after = 4) + value.seen + input.seen
}
fun box(): String {
    val value = Bucket<Number>()
    val projected: Bucket<out Number> = value
    return if (check(value, Bucket<Number>()) == 15 && projected.shadow("OK") == "OK") "OK" else "wrong input"
}
