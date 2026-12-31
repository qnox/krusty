package branches

fun noSubject(x: Int): String = when {
    x > 10 -> "big"
    x < 0 -> "negative"
    else -> "small"
}

fun subject(x: Int): String = when (x) {
    1 -> "one"
    2, 3, 4 -> "few"
    else -> "many"
}

fun bound(x: String): Int = when (val text = x + "!") {
    "a!" -> text.length
    else -> 0
}

fun statement(x: Int) {
    var seen = 0
    when (x) {
        0 -> seen = 1
        1 -> {
            seen = 2
        }
    }
}

fun exhaustive(flag: Boolean): Int = when (flag) {
    true -> 1
    false -> 0
}

fun guarded(x: Int, flag: Boolean): Int = when (x) {
    1 if flag -> 1
    else -> 2
}

fun computed(text: String): Int = when (text.length) {
    0 -> 1
    else -> 2
}

fun twice(x: Int, y: Int): Int {
    val first = when (x) {
        0 -> when (y) {
            0 -> 1
            else -> 2
        }
        else -> 3
    }
    return when (y) {
        1 -> first
        else -> 0
    }
}

fun floating(x: Double): Int = when (x) {
    0.0 -> 1
    else -> 2
}
