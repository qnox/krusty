// `subSequence` of a receiver typed `StringBuilder` cuts the units in use.

fun thrown(block: () -> CharSequence): String =
    try {
        block().toString()
    } catch (e: IndexOutOfBoundsException) {
        "outside"
    } catch (e: IllegalArgumentException) {
        "reversed"
    }

fun box(): String {
    val builder = StringBuilder("builder")
    var out = "${builder.subSequence(1, 3)} ${builder.subSequence(0, 0).length} ${builder.subSequence(4, 7)}"
    // The endpoints are read before the text is cut.
    out += " ${builder.subSequence(0, builder.append("!").length)}"
    out += " ${thrown { builder.subSequence(-1, 2) }} ${thrown { builder.subSequence(2, 9) }}"
    return if (out == "ui 0 der builder! outside outside") "OK" else out
}
