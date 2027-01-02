// WITH_STDLIB
@Target(AnnotationTarget.TYPE)
annotation class Marked

typealias Handler = @Marked (String) -> Unit
typealias Forwarded = Handler
typealias Handlers<E> = List<@Marked (E) -> Unit>
typealias Forwarded2<E> = Handlers<E>

// Each names an alias declared after it.
typealias Early = Later
typealias Later = Handler

class Events<E> {
    private val listeners: MutableList<Forwarded> = mutableListOf()

    fun run(block: Forwarded2<E>?, event: E): String {
        val seen = StringBuilder()
        val registry = object {
            fun register(handler: Handler) {
                listeners += handler
            }

            fun forward(handler: Forwarded, early: Early) {
                listeners += handler
                listeners += early
            }

            fun all(handlers: Forwarded2<E>) {
                for (handler in handlers) handler(event)
            }
        }
        registry.register { seen.append(it) }
        registry.forward({ seen.append(it) }, { seen.append(it) })
        for (listener in listeners) listener("O")
        if (block != null) registry.all(block)
        return seen.toString()
    }
}

fun box(): String {
    val tail = StringBuilder()
    val result = Events<String>().run(listOf({ it: String -> tail.append(it) }), "K") + tail
    return if (result == "OOOK") "OK" else result
}
