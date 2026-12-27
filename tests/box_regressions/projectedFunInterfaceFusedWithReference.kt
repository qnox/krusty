fun interface Consumer<T> {
    fun accept(t: T)
}

var seen = ""

fun record(value: Any) {
    seen += value
}

fun recordText(value: String) {
    seen += value
}

fun feed(consumer: Consumer<in String>) = consumer.accept("a")

fun box(): String {
    feed(::record)
    feed(::recordText)
    if (seen != "aa") return "fail: $seen"
    if (Consumer(::record) != Consumer(::record)) return "fail: equal references differ"
    return "OK"
}
