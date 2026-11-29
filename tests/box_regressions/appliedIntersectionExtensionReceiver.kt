interface Source<T>
class IntBox : Source<Int>

fun Source<Int>.intOnly(): Int = 1

fun <T> sourceAsInt(input: Source<T>): Int =
    if (input is IntBox) input.intOnly() else 0

fun box(): String =
    if (sourceAsInt(IntBox()) == 1) "OK" else "FAIL"
