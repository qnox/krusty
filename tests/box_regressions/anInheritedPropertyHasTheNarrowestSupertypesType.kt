// WITH_STDLIB
interface Narrow { val value: String }
interface Wide { val value: Any }
interface ViaNarrow : Narrow

// `Narrow` is listed first and reached again through `ViaNarrow`, so it sits below `Wide` in
// override order.
abstract class Both : Narrow, Wide, ViaNarrow
class B : Both() { override val value = "abc" }

fun member(b: Both) = b.value.length
fun implicit(b: Both) = with(b) { value.length }
fun Both.extension() = value.length

fun box(): String {
    val b = B()
    val result = "${member(b)} ${implicit(b)} ${b.extension()}"
    return if (result == "3 3 3") "OK" else result
}
