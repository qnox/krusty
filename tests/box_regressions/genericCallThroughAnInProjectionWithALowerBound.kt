// WITH_STDLIB
class Ref<X> {
    var value: X? = null
}

fun <R> put(ref: Ref<R>, value: R): String {
    ref.value = value
    return "$value"
}

fun <T> putThrough(ref: Ref<in T>, value: T) = put(ref, value)

fun <R> offer(ref: Ref<R>, value: R?): String {
    ref.value = value
    return "$value"
}

fun <T> offerThrough(ref: Ref<in T>, value: T?) = offer(ref, value)

fun box(): String {
    val ref = Ref<Any>()
    val put = putThrough(ref, "a")
    if (put != "a" || ref.value != "a") return "put: $put ${ref.value}"

    val offered = offerThrough(ref, null)
    if (offered != "null" || ref.value != null) return "offer: $offered ${ref.value}"

    return "OK"
}
