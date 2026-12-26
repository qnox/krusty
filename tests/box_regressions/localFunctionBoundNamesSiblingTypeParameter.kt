interface Collecting<A>
interface CPlant<A> : Collecting<A>
class Creator<A, C : Collecting<A>>(val tag: String)

// A bound that names a sibling type parameter is checked against the declared formals, not
// against the erased view the lifted function is emitted with.
fun box(): String {
    fun <B, D : Collecting<B>> parameter(f: Creator<B, D>): String = f.tag
    fun <B, D : Collecting<B>> nullable(f: Creator<B, D>?): String = f?.tag ?: "none"
    fun <B, D : Collecting<B>> result(tag: String): Creator<B, D> = Creator(tag)
    val first = parameter(Creator<String, CPlant<String>>("a"))
    val second = nullable<String, CPlant<String>>(null)
    val third = result<String, CPlant<String>>("c").tag
    return if (first + second + third == "anonec") "OK" else "fail: $first $second $third"
}
