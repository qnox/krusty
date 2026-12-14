package owner

interface Counter<T> {
    var count: T
}

private class TextCounter(override var count: String) : Counter<String>

fun newCounter(initial: String): Counter<String> = TextCounter(initial)
