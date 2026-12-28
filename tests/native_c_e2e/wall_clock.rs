use super::common::{expect_native_box, kotlin_native_box};

// PLATFORM-SPECIFIC: `kotlin.time.getSystemTimeNanos`, behind `Clock.System.now()`, is a private
// external of the Kotlin/Native standard library over the runtime's wall clock.
#[test]
fn the_native_system_clock_reads_the_wall_clock_since_1970() {
    let source = r#"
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
"#;
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeWallClock", "OK");
}
