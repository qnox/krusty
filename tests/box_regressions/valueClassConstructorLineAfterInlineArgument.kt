import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

data class Laps(val splits: List<Duration>, val best: Duration? = null)

fun box(): String {
    val laps = Laps(listOf(1500.milliseconds, 20.milliseconds), 20.milliseconds)
    return if (laps.best == 20.milliseconds && laps.splits.size == 2) "OK" else "FAIL:${laps.best}"
}
