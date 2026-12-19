// MODULE: producer
// FILE: Counter.kt
interface Counter<T> {
    var count: T
}

private class TextCounter(override var count: String) : Counter<String>

fun newCounter(initial: String): Counter<String> = TextCounter(initial)

fun updateInLibrary(counter: Counter<String>, value: String): String {
    counter.count = value
    return counter.count
}

// MODULE: main(producer)
// FILE: box.kt
private class LocalCounter(override var count: String) : Counter<String>

fun box(): String {
    val counter = newCounter("initial")
    if (updateInLibrary(counter, "library") != "library") return "FAIL: library setter"
    counter.count = "source"
    if (counter.count != "source") return "FAIL: source write to library override"

    val local: Counter<String> = LocalCounter("initial")
    local.count = "source"
    if (local.count != "source") return "FAIL: source write to source override"
    return updateInLibrary(local, "OK")
}
