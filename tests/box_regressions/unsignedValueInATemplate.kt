// An unsigned value in a string template is rendered by its class at the line of the template,
// whatever line its own expression ends on.
fun joined(n: UInt, l: ULong): String = "x" +
    n +
    (n +
        1u) +
    maxOf(l, 1uL) +
    "y"

fun alone(n: UInt): String = "${
    n + 1u}"

fun narrow(b: UByte, s: UShort): String {
    var text = ""
    text += b
    text += s + b
    return text
}

fun elements(values: List<UInt>, nullable: UInt?): String {
    var text = "$nullable"
    for (value in values) text += value + 1u
    return text + values[0] + nullable
}

fun box(): String {
    val text = joined(1u, 9uL) + " " + alone(4294967294u) + " " + narrow(200u, 1u) +
        " " + elements(listOf(1u, 2u), null)
    return if (text == "x129y 4294967295 200201 null231null") "OK" else text
}
