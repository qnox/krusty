fun String.next(): String = this + "x"

fun Any.tag(): String = "tag"

fun whileWithBreak(start: String): String {
    var e: Any? = start
    if (e == null) return "null"
    while (e is String) {
        if (e.length > 2) break
        e = e.next()
    }
    return e.tag()
}

fun whileOnlyWrites(start: Any?, rounds: Int): String {
    var e: Any? = start
    if (e == null) return "null"
    var i = 0
    while (i < rounds) {
        e = "value$i"
        i++
    }
    return e.tag()
}

fun doWhile(start: Any?): String {
    var e: Any? = start
    if (e == null) return "null"
    var k = 0
    do {
        e = "once"
        k++
    } while (k < 2)
    return e.tag()
}

fun box(): String {
    if (whileWithBreak("a") != "tag") return "whileWithBreak"
    if (whileOnlyWrites(1, 3) != "tag") return "whileOnlyWrites"
    if (doWhile(1) != "tag") return "doWhile"
    return "OK"
}
