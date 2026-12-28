open class Source(val compute: () -> String)

class Greeting(val word: String) {
    fun deferred(): Source {
        class Deferred : Source({ word })
        return Deferred()
    }
}

fun box() = Greeting("OK").deferred().compute()
