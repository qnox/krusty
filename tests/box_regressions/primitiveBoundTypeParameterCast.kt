@Suppress("UNCHECKED_CAST")
fun <T : Long> viaCast(): T = 42L as T

@Suppress("UNCHECKED_CAST")
fun <T : Long> withDefault(value: T = 42L as T): Long = value

fun box(): String {
    if (viaCast<Long>() != 42L) return "Fail 1"
    if (withDefault<Long>() != 42L) return "Fail 2"
    if (withDefault(1L) != 1L) return "Fail 3"
    return "OK"
}
