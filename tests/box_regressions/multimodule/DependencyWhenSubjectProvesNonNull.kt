// A library `when` over a nullable parameter, with a guard on its `null` branch, passes the
// parameter to a function that takes the non-null type in its `else` branch, as ktor's
// `OutgoingContent.setProperty` does. The serialized call reads the parameter bare: the `when`
// subject's `null` test proves it non-null.
// MODULE: lib
class AttributeKey<T : Any>(val name: String)

class Attributes {
    private val map = HashMap<String, Any>()

    fun <T : Any> put(key: AttributeKey<T>, value: T) {
        map[key.name] = value
    }

    fun <T : Any> remove(key: AttributeKey<T>) {
        map.remove(key.name)
    }

    fun size(): Int = map.size
}

open class Content {
    private var extension: Attributes? = null

    open fun <T : Any> setProperty(key: AttributeKey<T>, value: T?) {
        when (value) {
            null if extension == null -> return
            null -> extension?.remove(key)
            else -> (extension ?: Attributes().also { extension = it }).put(key, value)
        }
    }

    fun count(): Int = extension?.size() ?: 0
}

// MODULE: main(lib)
fun box(): String {
    val content = Content()
    val first = AttributeKey<String>("first")
    val second = AttributeKey<String>("second")
    content.setProperty(first, null)
    if (content.count() != 0) return "fail: removed from nothing ${content.count()}"
    content.setProperty(first, "x")
    content.setProperty(second, "y")
    if (content.count() != 2) return "fail: stored ${content.count()}"
    content.setProperty(first, null)
    if (content.count() != 1) return "fail: removed ${content.count()}"
    return "OK"
}
