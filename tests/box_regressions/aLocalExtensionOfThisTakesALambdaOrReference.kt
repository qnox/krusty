interface Source {
    fun read(): String
    fun read(count: Long): String
}

class Bytes : Source {
    override fun read() = "all"
    override fun read(count: Long) = "some"
}

fun mark(text: String): String = "[$text]"

fun mark(number: Int): String = "#$number"

class Body {
    val tag = "body"

    fun consume(limit: Int, read: (Int) -> String): String = "member " + read(limit)

    fun summary(): String {
        fun Body.consume(read: (Source, Long) -> String): String = read(Bytes(), 1L)
        return consume(Source::read)
    }

    fun literal(): String {
        fun Body.consume(read: (String) -> String): String = read(tag)
        return consume { it + "!" }
    }

    fun named(): String {
        fun Body.consume(read: (String) -> String): String = read(tag)
        return consume(::mark)
    }

    fun passedOver(): String {
        fun Body.consume(read: (String) -> String): String = read(tag)
        return consume(3) { number -> mark(number) }
    }
}

fun Body.generic(): String {
    fun <T> T.describe(block: (T) -> String): String = block(this)
    return describe { it.tag + "?" }
}

fun box(): String {
    val body = Body()
    val results = listOf(
        body.summary(),
        body.literal(),
        body.named(),
        body.passedOver(),
        body.generic(),
    ).joinToString()
    return if (results == "some, body!, [body], member #3, body?") "OK" else results
}
