// A dependency class's `init` block declares a `var` that an inline lambda updates. On Native the
// constructor is lowered from the library's KLIB, where the `var` lives in a shared cell the
// lambda captures, and an object literal's `init` block leaves the enclosing body's captured
// `var`s in their cells.
// MODULE: lib
class Accumulator(items: List<String>) {
    val total: Int
    val count: Int

    init {
        var sum = 0
        var seen = 0
        items.forEach {
            sum += it.length
            seen++
        }
        total = sum
        count = seen
    }
}

fun plain(items: List<String>): String {
    var sum = 0
    var seen = 0
    items.forEach {
        sum += it.length
        seen++
    }
    return "$sum/$seen"
}

fun plainAdd(items: List<String>): String {
    var sum = 0
    var seen = 0
    items.forEach {
        sum += it.length
        seen += 1
    }
    return "$sum/$seen"
}

fun plainOne(items: List<String>): String {
    var sum = 0
    items.forEach {
        sum += it.length
    }
    return "$sum"
}

fun afterObjectLiteral(items: List<String>): String {
    val o = object {
        val seen: Int

        init {
            var count = 0
            items.forEach { count++ }
            seen = count
        }
    }
    var sum = 0
    items.forEach { sum += it.length }
    return "${o.seen}/$sum"
}

fun summarize(items: List<String>): String {
    val accumulator = Accumulator(items)
    return "${accumulator.total}/${accumulator.count}"
}

// MODULE: main(lib)
fun box(): String {
    val one = plainOne(listOf("a", "bcd", "ef"))
    if (one != "6") return "one " + one
    val add = plainAdd(listOf("a", "bcd", "ef"))
    if (add != "6/3") return "add " + add
    val literal = afterObjectLiteral(listOf("a", "bcd", "ef"))
    if (literal != "3/6") return "literal " + literal
    val summary = summarize(listOf("a", "bcd", "ef"))
    return if (summary == "6/3") "OK" else summary
}
