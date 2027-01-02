internal class Collector {
    val seen = StringBuilder()

    inline fun each(f: (Int) -> Unit) {
        twice(f)
    }

    private inline fun twice(f: (Int) -> Unit) {
        f(1)
        f(2)
    }
}

fun box(): String {
    val collector = Collector()
    collector.each { collector.seen.append(it) }
    if (collector.seen.toString() != "12") return "Fail: ${collector.seen}"
    return "OK"
}
