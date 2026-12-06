// The declaration of an inline function with a reified parameter constructs a closure that builds
// a lambda whose function type names the parameter. kotlinc marks the construction of every class
// on that path, a suspend lambda included, so a call site regenerates them. The function is only
// declared here: the class files are what is compared.
class Hub {
    val handlers = ArrayList<(Any) -> Boolean>()

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> subscribe(handler: (T) -> Unit) {
        handlers.add { handler(it as T); true }
    }
}

suspend fun <T> scoped(block: suspend () -> T): T = block()

fun <T> plain(block: () -> T): T = block()

suspend inline fun <reified E : Any> Hub.awaitEvent(): Int =
    scoped {
        subscribe<E> {}
        handlers.size
    }

inline fun <reified E : Any> Hub.listen(): Int =
    plain {
        subscribe<E> {}
        handlers.size
    }

// A suspend lambda that only builds a reifying lambda is marked, and so is the suspend lambda that
// constructs it.
suspend inline fun <reified E : Any> Hub.awaitNested(): Int =
    scoped {
        scoped {
            subscribe<E> {}
            handlers.size
        }
    }

fun box(): String = "OK"
