// `also` passes its receiver to the block and returns it. Each of the two reads takes the form its
// own consumer needs: the carrier for a value class use, the box where the result is widened.
var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Held<T>(val value: T)

fun read(count: Count): Int = count.also { log += "r$it;" }.raw + 1

fun widened(count: Count): Any = count.also { log += "w$it;" }

fun widenedAfterLoop(count: Count): Any {
    return count.also { seen ->
        var index = 0
        while (index < 2) {
            log += "l$seen;"
            index++
        }
    }
}

fun chained(held: Held<String>): String =
    held.also { log += "a$it;" }
        .apply { log += "b$this;" }
        .also { log += "c$it;" }
        .value

fun appliedTwice(count: Count): Count =
    count.apply { log += "d$this;" }.apply { log += "e$this;" }

fun box(): String {
    if (read(Count(1)) != 2) return "read: $log"
    if (widened(Count(2)) != Count(2)) return "widened: $log"
    if (widenedAfterLoop(Count(3)) != Count(3)) return "loop: $log"
    if (chained(Held("x")) != "x") return "chained: $log"
    if (appliedTwice(Count(4)) != Count(4)) return "applied twice: $log"
    val expected = "rCount(raw=1);wCount(raw=2);lCount(raw=3);lCount(raw=3);" +
        "aHeld(value=x);bHeld(value=x);cHeld(value=x);dCount(raw=4);eCount(raw=4);"
    return if (log == expected) "OK" else "log: $log"
}
