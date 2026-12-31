package discarded

fun counted(): Int = 1

fun middle(): Int {
    counted()
    return counted()
}

fun last() {
    counted()
}

fun branched(flag: Boolean) {
    if (flag) counted()
    if (flag) {
        counted()
    } else {
        counted()
    }
}

fun chosen(flag: Boolean) {
    when {
        flag -> counted()
        else -> counted()
    }
}

fun read(value: Int) {
    value
    "text"
    value + 1
}

fun tried(tried: Boolean) {
    try {
        counted()
    } catch (e: Exception) {
        counted()
    } finally {
        counted()
        counted()
    }
    if (tried) {
        counted()
    }
}

fun skipped(value: Int) {
    if (value > 0) {
        counted()
        counted()
    }
    when (value) {
        1 -> {
            counted()
        }
        2 -> counted()
    }
}
