
class Bucket<A> {
    fun many(vararg values: A): String = "member"
}
fun Bucket<*>.many(vararg values: Int): String = "extension"
fun box(): String {
    val projected: Bucket<out Number> = Bucket<Number>()
    val star: Bucket<*> = Bucket<Number>()
    return if (projected.many(1, 2) == "extension" && star.many(3) == "extension") "OK" else "wrong rung"
}
