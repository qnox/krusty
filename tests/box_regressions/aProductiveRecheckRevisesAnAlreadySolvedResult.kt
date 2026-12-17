class Seed {
    fun result(): String = "1"
}

class Out {
    var text = ""
    fun add(part: String) { text += part }
}

fun <T> build(block: Out.() -> T): String {
    val out = Out()
    out.block()
    return out.text
}

class Pick {
    fun <T, R> Out.revise(
        first: () -> R,
        transform: (T) -> R,
        seed: () -> T,
        use: (R) -> String,
    ) {
        add(use(first()))
        add(use(transform(seed())))
    }

    fun revised(): String = build {
        revise(
            first = { 1 },
            transform = { it.result() },
            seed = { Seed() },
            use = { it.toString() },
        )
    }
}

fun box(): String {
    val result = Pick().revised()
    return if (result == "11") "OK" else result
}
