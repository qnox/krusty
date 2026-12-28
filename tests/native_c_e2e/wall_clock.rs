use super::common::{expect_native_box, kotlin_native_box};

// The program is portable (`Clock.System.now()`); it lives in the shared inventory and runs on every
// backend there. This leaf guards the Native runtime's read of the wall clock strictly.
#[test]
fn the_native_system_clock_reads_the_wall_clock_since_1970() {
    let source = include_str!("../box_regressions/SystemClockReadsTheWallClock.kt");
    if let Some(answer) = kotlin_native_box(source) {
        assert_eq!(answer, "OK");
    }
    expect_native_box(source, "NativeWallClock", "OK");
}
