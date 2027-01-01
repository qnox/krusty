// WITH_STDLIB
// A `lateinit var`: reading it before it is assigned throws (an
// `UninitializedPropertyAccessException`, which only the JVM standard library makes public, so the
// program catches its supertype); once assigned, it reads back the last value written.

class Holder {
    lateinit var value: String
}

fun box(): String {
    val holder = Holder()
    val early = try {
        holder.value
    } catch (e: RuntimeException) {
        "unset"
    }
    if (early != "unset") return "Fail: read before assignment gave $early"
    holder.value = "first"
    if (holder.value != "first") return "Fail first: ${holder.value}"
    holder.value = "OK"
    return holder.value
}
