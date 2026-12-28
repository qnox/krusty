use super::common::{expect_native_box, kotlin_native_box};

// PLATFORM-SPECIFIC: `kotlin.system.getTimeMillis`, `getTimeMicros` and `getTimeNanos` exist only
// in the Kotlin/Native standard library, as externals over the runtime's monotonic clock.
#[test]
fn the_native_system_clock_reads_advance_in_their_own_units() {
    let source = r#"
@file:Suppress("DEPRECATION_ERROR")

import kotlin.system.getTimeMicros
import kotlin.system.getTimeMillis
import kotlin.system.getTimeNanos

fun box(): String {
    val millis = getTimeMillis()
    val micros = getTimeMicros()
    val nanos = getTimeNanos()
    if (millis <= 0L || micros <= 0L || nanos <= 0L) return "not positive: $millis $micros $nanos"
    // The three reads are of one clock, so each unit is a thousand times the one before it, up to
    // the time the later reads took.
    if (micros / 1000L < millis) return "micros behind millis: $micros $millis"
    if (nanos / 1000L < micros) return "nanos behind micros: $nanos $micros"
    if (nanos / 1_000_000L - millis > 1000L) return "units disagree: $nanos $millis"
    val first = getTimeNanos()
    var spin = 0
    while (getTimeNanos() == first && spin < 1_000_000) spin++
    if (getTimeNanos() <= first) return "the clock does not advance"
    return "OK"
}
"#;
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeMonotonicClock", "OK");
}
