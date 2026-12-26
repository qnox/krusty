// WITH_STDLIB
import kotlin.reflect.KClass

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

open class Tags {
    var last = ""

    fun <T : Any> tag(type: KClass<T>, tag: T?): Tags {
        last = "${type.simpleName}=$tag"
        return this
    }

    open fun tag(tag: Any?): Tags = tag(Any::class, tag)

    open fun <T> tag(type: Class<in T>, tag: T?) = tag(type.kotlin, tag)
}

fun box(): String {
    val ref = Ref<Any>()
    val put = putThrough(ref, "a")
    if (put != "a" || ref.value != "a") return "put: $put ${ref.value}"

    val offered = offerThrough(ref, null)
    if (offered != "null" || ref.value != null) return "offer: $offered ${ref.value}"

    val typed = Tags().tag(CharSequence::class.java, "b").last
    if (typed != "CharSequence=b") return "typed: $typed"

    val untyped = Tags().tag("c").last
    if (untyped != "Any=c") return "untyped: $untyped"

    return "OK"
}
