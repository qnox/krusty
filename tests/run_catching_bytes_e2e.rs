//! `runCatching` is expanded from its library bytecode like any other inline function, so the
//! bytes match kotlinc's: the `Result.Companion` read it keeps on both paths, the frame `nop`s and
//! the slot its result shares with the lambda's `$i$a` marker.
use super::common;

const SOURCE: &str = include_str!("box_regressions/RunCatchingBytes.kt");

#[test]
fn run_catching_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc("RunCatchingBytes", SOURCE, "RunCatchingBytesKt");
    common::assert_class_code_matches_kotlinc("RunCatchingBytes", SOURCE, "Holder");
}
