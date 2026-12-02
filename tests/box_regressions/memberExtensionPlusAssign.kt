class Sink {
    var written = 0
}

class Calculator(private val width: Int) {
    val bytes: ByteArray get() = ByteArray(width)
}

class Secrets {
    fun build(): Int {
        val calculator = Calculator(3)
        val sink = Sink()
        sink += calculator.bytes
        sink += ByteArray(2)
        return sink.written
    }

    operator fun Sink.plusAssign(data: ByteArray) {
        written += data.size
    }
}

class Counter {
    var total = 0
}

class Tally {
    fun sum(): Int {
        val counter = Counter()
        counter += 2
        counter += 3
        return counter.total
    }

    operator fun Counter.plusAssign(amount: Int) {
        total += amount
    }
}

fun box(): String {
    if (Secrets().build() != 5) return "fail bytes"
    if (Tally().sum() != 5) return "fail counter"
    return "OK"
}
