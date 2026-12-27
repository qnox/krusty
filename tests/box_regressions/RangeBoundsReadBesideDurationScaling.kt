import kotlin.time.Duration.Companion.milliseconds

// Scaling a Duration clamps through the stdlib's range overloads, so a program that also reads the
// bounds of a generic range reaches the stdlib's own range classes together with the interface
// reads that reach them. Both halves pass alone.
fun box(): String {
    val scaled = (1500L.milliseconds * 3).inWholeMilliseconds
    val letters = "a".."c"
    if (scaled != 4500L) return "fail: scaled $scaled"
    if (letters.start != "a") return "fail: start ${letters.start}"
    if (letters.endInclusive != "c") return "fail: endInclusive ${letters.endInclusive}"
    return "OK"
}
