// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: `Class<in T>` and `Class.kotlin` exist only on the JVM. This is the okhttp
// `Request.Builder.tag` shape.
import kotlin.reflect.KClass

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
    val typed = Tags().tag(CharSequence::class.java, "b").last
    if (typed != "CharSequence=b") return "typed: $typed"

    val untyped = Tags().tag("c").last
    if (untyped != "Any=c") return "untyped: $untyped"

    return "OK"
}
