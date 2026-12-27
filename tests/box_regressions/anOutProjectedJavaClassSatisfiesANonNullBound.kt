// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: the receivers are Java classes. This is okhttp's `Request.tag(type)`.
val <T : Any> Class<T>.simple: String
    get() = simpleName

fun <T> named(type: Class<out T>): String = type.kotlin.simpleName + "/" + type.simple

fun box(): String {
    val name = named(String::class.java)
    return if (name == "String/String") "OK" else "fail: $name"
}
