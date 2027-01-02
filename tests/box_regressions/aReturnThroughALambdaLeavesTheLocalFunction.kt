// WITH_STDLIB

class Initialized {
    val found: String

    init {
        val fallback = "f"
        fun search(limit: Int): String? {
            "abc".forEach { c -> if (limit > 0) return "$c$fallback" }
            return null
        }
        found = search(1) ?: fallback
    }
}

fun widened(): Int {
    fun boxed(): Any? {
        "a".let { return 1 }
    }
    fun long(): Long {
        "a".let { return 2 }
    }
    return (boxed() as Int) + long().toInt()
}

fun nested(): String {
    fun outer(): Long {
        fun inner(): Any { "a".let { "b".let { return 'c' } } }
        "a".let { return inner().toString().length.toLong() }
    }
    return outer().toString()
}

fun box(): String {
    val got = Initialized().found + widened() + nested()
    return if (got == "af31") "OK" else "fail: $got"
}
