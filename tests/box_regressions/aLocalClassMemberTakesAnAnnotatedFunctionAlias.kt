// WITH_STDLIB
@Target(AnnotationTarget.TYPE)
annotation class Marked

typealias Handler = @Marked (String) -> Unit
typealias Handlers<E> = List<@Marked (E) -> Unit>

class Events<E> {
    private val listeners: MutableList<Handler> = mutableListOf()

    fun run(block: Handlers<E>?, event: E): String {
        val seen = StringBuilder()
        val registry = object {
            fun register(handler: Handler) {
                listeners += handler
            }

            fun all(handlers: Handlers<E>) {
                for (handler in handlers) handler(event)
            }
        }
        registry.register { seen.append(it) }
        for (listener in listeners) listener("O")
        if (block != null) registry.all(block)
        return seen.toString()
    }
}

fun box(): String {
    val tail = StringBuilder()
    val head = Events<String>().run(listOf({ it: String -> tail.append(it) }), "K")
    return head + tail
}
