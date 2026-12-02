// WITH_STDLIB
import kotlin.time.Duration.Companion.seconds
import kotlin.time.DurationUnit
import kotlin.time.toDuration

fun box(): String {
    if (5.toDuration(DurationUnit.SECONDS).inWholeSeconds != 5L) return "fail seconds"
    if (2.toDuration(DurationUnit.MINUTES).inWholeSeconds != 120L) return "fail minutes"
    if (90.seconds.inWholeMinutes != 1L) return "fail whole minutes"
    if (1500.toDuration(DurationUnit.MILLISECONDS).inWholeSeconds != 1L) return "fail millis"
    return "OK"
}
