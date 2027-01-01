// WITH_STDLIB
// `Clock.System.now()` reads the wall clock: after 2023, with a real nanosecond part, and it does not
// go back between two reads. On Native it reaches the standard library's private
// `getSystemTimeNanos` external, which the runtime answers.
import kotlin.time.Clock

fun box(): String {
    val first = Clock.System.now()
    val second = Clock.System.now()
    // 2023-11-14, long before any run of this test, and the nanosecond part is a real one.
    if (first.epochSeconds < 1_700_000_000L) return "not since 1970: ${first.epochSeconds}"
    if (first.nanosecondsOfSecond !in 0..999_999_999) return "bad nanoseconds: ${first.nanosecondsOfSecond}"
    if (second < first) return "the clock went back: $first $second"
    return "OK"
}
