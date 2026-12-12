class Inv<T>(val value: T)

class Wrapper<T : Any>(val value: T)

val <T> Inv<T>.nonNull: Wrapper<T & Any>? get() = value?.let { Wrapper(it) }

fun load(index: Int): Inv<*>? = if (index == 1) null else Inv(index)

fun box(): String {
    val out = listOf(0, 1, 2).mapNotNull { index -> load(index)?.nonNull }
        .mapNotNull { w -> w to w.value.toString() }
        .map { it.second }
    return if (out == listOf("0", "2")) "OK" else "FAIL $out"
}
