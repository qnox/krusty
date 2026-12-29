interface Source {
    fun read(): String
    fun read(count: Int): String
}

class Letters : Source {
    override fun read() = "O"
    override fun read(count: Int) = "K".repeat(count)
}

abstract class Body {
    abstract fun source(): Source

    fun plain(): String = use(Source::read)

    fun inferred() = consume(Source::read) { it.length }

    fun counted(): String = take(Source::read)

    private fun Body.use(consumer: (Source) -> String): String = consumer(source())

    private inline fun <T : Any> Body.consume(consumer: (Source) -> T, size: (T) -> Int): T {
        val result = consumer(source())
        size(result)
        return result
    }

    private fun <T> Body.take(consumer: (Source, Int) -> T): T = consumer(source(), 1)
}

fun box(): String {
    val body = object : Body() {
        override fun source(): Source = Letters()
    }
    if (body.plain() != "O") return "plain"
    if (body.inferred() != "O") return "inferred"
    return body.plain() + body.counted()
}
